//! Which pipelines are finished for this program (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! What [`super::compiled`] keeps is the first half of the compiler's work. The other half, the code the card runs, the driver gives to Windows, which keeps
//! it in a folder that belongs to the path of the program ([`Place`]) and says nowhere what it has. So the names of those that are finished are written
//! down here, one file for each such folder. It begins with the card, its driver and the time Windows' file was made: if somebody empties the folder,
//! as Windows offers when it tidies up, there is another file afterwards, and everything is finished once more.
//!
//! Windows' file may also stay and lose some of what it had, and nothing says so: the names here then promise what is not there, and each such pipeline
//! costs the driver 50 to 300 ms of work when a draw first wants it, though its first half is kept. The game counts those ([`Watch`]). With enough of them
//! it leaves a mark ([`Mark`]), and the next step before play goes through all names once more: what Windows still has is loaded in a millisecond or two,
//! and only what is gone is made. Windows may lose some again later, so it is done again, but not sooner than [`COOLDOWN`] after the last time and no
//! more than [`REPAIRS`] times for each of Windows' files: where it does not help, it is not done at every start. What a run misses in between, and after
//! the last time, is written down by name ([`Watch`]), and the next step before play makes those few alone. `LARP_PC_STALE_CACHE_REPAIR=0` does without.
//!
//! AMD's driver has the finished code in files of its own, and what [`super::compiled`] keeps is next to nothing without them. When they are emptied (as
//! its settings offer), Windows' file stays the one it was, and what a session draws with would be compiled whole while somebody plays, until enough of
//! it was slow. So a start on such a card looks at when those files were made ([`super::driver::Amds`]): if none is as old as the last name written down
//! here, or none is left of those an earlier start saw ([`judge`]), the names are gone through again before play. Anything less sure changes nothing.
//! `LARP_PC_DRIVER_EPOCH=0` does without that. (After `driver_held.rs` of EngineHook, GPL-3.0-or-later.)
//!
//! And Windows may keep nothing at all though its file is there. So behind a preparation the file's length is held against the number of names
//! ([`Mark::bears_out`]): what it cannot have is not taken for finished, and the next start makes it once more ([`Mark::ungrown`]).
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::hash::BuildHasherDefault;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

use super::compiled::{HEAD, Name};
use super::driver::{Amds, Place};
use super::fast::Sum;
use super::prepare::Access;

/// (What the first kind named was not always there: [`super::driver::without_its_own`]. Nor was what the second did: [`super::driver::probe_cache`].)
const TAG: &[u8; 8] = b"HPCDONE3";
/// What the marks beside the names begin with. (The first kind was said of names of the second.)
pub(super) const MARKS: &[u8; 8] = b"HPCSTAL2";
const EACH: usize = size_of::<Name>();
const BUFFER: usize = 64 << 10;
type Names = HashSet<Name, BuildHasherDefault<Sum>>;

/// See the module.
pub(super) struct Finished {
    /// The file, written at its end only, and what stands in it.
    known: Access<(BufWriter<File>, Names)>,
    failed: AtomicBool,
}

impl Finished {
    /// `folder`: where the first halves are kept, `head`: what theirs begin with ([`super::compiled::card`]).
    pub(super) fn open(folder: &Path, head: &[u8; HEAD], place: &Place) -> std::io::Result<Finished> {
        Self::open_with(folder, head, place, super::prepare::fast())
    }

    fn open_with(folder: &Path, head: &[u8; HEAD], place: &Place, fast: bool) -> std::io::Result<Finished> {
        let begins = [&TAG[..], head, &place.made.to_le_bytes()].concat();
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(folder.join(format!("finished-{}.bin", place.name)))?;
        let mut have = Vec::with_capacity(file.metadata()?.len() as usize);
        file.read_to_end(&mut have)?;
        let mut known = Names::default();
        if let Some(names) = have.strip_prefix(&begins[..]) {
            known.reserve(names.len() / EACH);
            known.extend(names.as_chunks::<EACH>().0.iter().map(|name| Name::from_le_bytes(*name)));
            // (The last one may have been cut short. A whole file is left as it is: to Windows the same length anew is a change, and by its time the file
            // says when the last name was written down: [`Mark::marked`].)
            let whole = (begins.len() + names.len() / EACH * EACH) as u64;
            if whole != have.len() as u64 {
                file.set_len(whole)?;
            }
            file.seek(SeekFrom::Start(whole))?;
        } else {
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&begins)?;
        }
        let file = BufWriter::with_capacity(if fast { BUFFER } else { 0 }, file);
        Ok(Finished { known: Access::new((file, known), fast), failed: AtomicBool::new(false) })
    }

    pub(super) fn has(&self, name: Name) -> bool {
        self.known.read(|(_, names)| names.contains(&name))
    }

    /// The driver has finished it. (If that cannot be written down, it is done once more at another start.)
    pub(super) fn add(&self, name: Name) {
        self.known.write(|(file, names)| {
            if !names.insert(name) {
                return;
            }
            let write = file.write_all(&name.to_le_bytes()).and_then(|()| {
                if file.buffer().len() >= BUFFER { file.flush() } else { Ok(()) }
            });
            if let Err(why) = write {
                self.failed.store(true, Relaxed);
                tracing::warn!(%why, "PC renderer: could not record a finished pipeline");
            }
        });
    }

    pub(super) fn flush(&self) -> bool {
        if let Err(why) = self.known.write(|(file, _)| file.flush()) {
            self.failed.store(true, Relaxed);
            tracing::warn!(%why, "PC renderer: could not flush finished pipelines");
        }
        !self.failed.load(Relaxed)
    }
}

/// Work of the driver's, for a pipeline from disk, from which on its other half was not there. (Time a thread only waits does not count: Windows locks its
/// file now and then.)
const SLOW: Duration = Duration::from_millis(50);
/// So many of those in one run are no accident. Of some 65 logs of 0.8.1 and 0.8.2 most had none, five had one and one had two; one had 4, and six had
/// 7 to 36.
const MANY: u32 = 6;
/// If a run misses more than this of what was gone through before, Windows keeps next to nothing here, and making them before each play does not help.
const FEW: usize = 256;
/// So long after the names were gone through for that, it is not done again.
const COOLDOWN: Duration = Duration::from_secs(24 * 3600);
/// So many times at the most for one of Windows' files.
const REPAIRS: u8 = 3;

/// What comes of finding once more that Windows lost some.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Repair {
    Now,
    /// Not before so much time is over.
    Cooling(Duration),
    /// Done [`REPAIRS`] times.
    Spent,
}

/// `done`: how many times it was done, and when last.
fn may_repair(done: Option<(u8, SystemTime)>, now: SystemTime) -> Repair {
    let Some((times, last)) = done else { return Repair::Now };
    if times >= REPAIRS {
        return Repair::Spent;
    }
    // (A clock set back counts as no time gone by.)
    let left = COOLDOWN.saturating_sub(now.duration_since(last).unwrap_or_default());
    if left.is_zero() { Repair::Now } else { Repair::Cooling(left) }
}

/// Whether what Windows lost is looked for and made again.
pub(super) fn repairs() -> bool {
    super::dlss_inputs::says("LARP_PC_STALE_CACHE_REPAIR")
}

/// What AMD's files say of the names that were written down until a certain time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// Some of them are as old as the names.
    There,
    /// What was finished then is not there any more, and why that is sure.
    Gone(&'static str),
    /// Nobody can say.
    Unknown,
}

/// `made`: when each of the files was made. The driver makes them when a program opens the card and goes on writing in the same ones, so they are older
/// than the last name that was written down (`marked`). `seen`: an earlier start saw some.
fn judge(made: &[SystemTime], marked: SystemTime, now: SystemTime, seen: bool) -> Held {
    match made.iter().min() {
        None if seen => Held::Gone("its files are gone"),
        None => Held::Unknown,
        // (Somebody set the clock back.)
        Some(first) if *first > now || marked > now => Held::Unknown,
        Some(first) if *first > marked => Held::Gone("all its files were made after that"),
        Some(_) => Held::There,
    }
}

/// With fewer names than this the file's length says nothing: Windows has the last 4 MB in a journal beside it.
const TELLING: u64 = 4096;
/// Windows' file has at least so many bytes for each name. (Whole ones had 2.9 to 11 KiB with NVIDIA's driver; one that never grew has 4 to 60 KiB for all.)
const LEAST: u64 = 256;

/// Whether a file of so many bytes can have the finished code of so many pipelines. None: nobody can say.
fn can_have(bytes: u64, names: u64) -> Option<bool> {
    (names >= TELLING).then(|| bytes >= names.saturating_mul(LEAST))
}

/// So many times in a row the names are gone through again because AMD's files are others. A driver that makes them anew at every start would have it done
/// before every play.
const IN_A_ROW: u8 = 2;

/// The file is not there any more, or never was.
fn gone(file: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file) {
        Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
        _ => Ok(()),
    }
}

/// Puts a file in the place of another in one step: whatever fails, the old one is whole.
fn replace(file: &Path, with: &[u8]) -> std::io::Result<()> {
    let anew = file.with_extension("new");
    std::fs::write(&anew, with).and_then(|()| std::fs::rename(&anew, file)).inspect_err(|_| {
        let _ = std::fs::remove_file(&anew);
    })
}

/// What is known of one of Windows' files beside the names: that it lost some of them, or that they were all gone through again because of that. Both
/// are for this card, driver and file only, as the names are.
pub(super) struct Mark {
    finished: PathBuf,
    stale: PathBuf,
    repaired: PathBuf,
    /// The names of those that a run missed, where not all are gone through again.
    missed: PathBuf,
    /// Says that Windows' file did not grow while everything was compiled.
    ungrown: PathBuf,
    /// The card is NVIDIA's. (What the others' drivers give Windows nobody has measured; AMD's keeps the finished code itself.)
    nvidias: bool,
    says: Vec<u8>,
    /// Says that a start saw files of AMD's driver, and how many times in a row the names were gone through again because of them.
    seen: PathBuf,
    /// Those files, on AMD's cards.
    amds: Option<Amds>,
}

impl Mark {
    pub(super) fn new(folder: &Path, head: &[u8; HEAD], place: &Place) -> Mark {
        let file = |what: &str| folder.join(format!("{what}-{}.bin", place.name));
        Mark {
            finished: file("finished"),
            stale: file("stale"),
            repaired: file("repaired"),
            missed: file("missed"),
            ungrown: file("ungrown"),
            // (Behind eight bytes that say what the files are: [`super::compiled::card`].)
            nvidias: head[8..12] == super::driver_profile::NVIDIA.to_le_bytes(),
            says: [&MARKS[..], head, &place.made.to_le_bytes()].concat(),
            seen: file("driver"),
            amds: Amds::here(),
        }
    }

    fn stands(&self, file: &Path) -> bool {
        std::fs::read(file).is_ok_and(|have| have == self.says)
    }

    /// How many times the names were gone through again because Windows lost some, and when last.
    fn done(&self) -> Option<(u8, SystemTime)> {
        let have = std::fs::read(&self.repaired).ok()?;
        let times = match have.strip_prefix(&self.says[..])? {
            // (Earlier versions did it once and wrote no number.)
            [] => 1,
            &[times] => times,
            _ => return None,
        };
        let when = std::fs::metadata(&self.repaired).and_then(|m| m.modified()).ok()?;
        Some((times, when))
    }

    /// The names are to be gone through again.
    pub(super) fn is_stale(&self) -> bool {
        self.stands(&self.stale) || !self.missed().is_empty() || self.lost().is_some()
    }

    /// What a run missed and is to be made again, for this card, driver and file.
    fn missed(&self) -> Vec<Name> {
        let have = std::fs::read(&self.missed).unwrap_or_default();
        have.strip_prefix(&self.says[..]).map_or_else(Vec::new, |names| names.as_chunks::<EACH>().0.iter().map(|name| Name::from_le_bytes(*name)).collect())
    }

    /// Writes that down, or, with too many of them, that there is nothing to make.
    fn misses(&self, names: &[Name]) -> std::io::Result<()> {
        if names.len() > FEW {
            return gone(&self.missed);
        }
        replace(&self.missed, &[&self.says[..], names.iter().flat_map(|name| name.to_le_bytes()).collect::<Vec<_>>().as_slice()].concat())
    }

    /// What was missed is made or is not to be: the list goes, but only behind everything it was for. (Where it cannot, it says nothing at least.)
    fn no_longer_missed(&self) {
        if let Err(why) = gone(&self.missed).or_else(|_| std::fs::write(&self.missed, &self.says)) {
            tracing::warn!(%why, "PC renderer: the list of the pipelines the driver shader cache dropped again is still there, and they are looked at once more at the next start");
        }
    }

    /// Takes what was missed out of the names, and leaves the others. If that fails, the names and the list are as they were, for another start.
    fn forget(&self, missed: &[Name]) -> std::io::Result<()> {
        let have = match std::fs::read(&self.finished) {
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            have => have?,
        };
        let begins = [&TAG[..], &self.says[MARKS.len()..]].concat();
        // (Names of another card, driver or file are not meant.)
        if let Some(names) = have.strip_prefix(&begins[..]) {
            let missed: Names = missed.iter().copied().collect();
            let mut left = begins;
            left.extend(names.as_chunks::<EACH>().0.iter().filter(|name| !missed.contains(&Name::from_le_bytes(**name))).flatten());
            replace(&self.finished, &left)?;
        }
        self.no_longer_missed();
        Ok(())
    }

    /// The file of the names, if they are of this card, driver and file of Windows'.
    fn named(&self) -> Option<std::fs::Metadata> {
        let mut file = File::open(&self.finished).ok()?;
        let mut begins = vec![0; self.says.len()];
        file.read_exact(&mut begins).ok()?;
        let ours = begins.strip_prefix(TAG).is_some_and(|of| of == &self.says[MARKS.len()..]);
        file.metadata().ok().filter(|_| ours)
    }

    /// When the last name was written down.
    fn marked(&self) -> Option<SystemTime> {
        self.named()?.modified().ok()
    }

    /// Whether Windows' file, `bytes` long now, can have what the names say it has. None: nobody can say. (That it is longer than before says less: a
    /// run that finds everything there adds nothing to it.)
    pub(super) fn bears_out(&self, bytes: u64) -> Option<bool> {
        let names = self.named().filter(|_| self.nvidias)?.len().saturating_sub(self.says.len() as u64) / EACH as u64;
        can_have(bytes, names)
    }

    /// Windows' file has next to nothing of what was compiled, so the names go. Whether the next start is to make it all once more: that is done once for
    /// each of Windows' files, or a PC where Windows never keeps anything would compile before every play.
    pub(super) fn ungrown(&self) -> std::io::Result<bool> {
        let first = !self.stands(&self.ungrown);
        if first {
            std::fs::write(&self.ungrown, &self.says)?;
        }
        match std::fs::remove_file(&self.finished) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
            _ => Ok(first),
        }
    }

    /// It has it: should it lose it all one day, that is the first time again.
    pub(super) fn grown(&self) {
        let _ = std::fs::remove_file(&self.ungrown);
    }

    fn noted(&self) -> Option<u8> {
        match std::fs::read(&self.seen).ok()?.strip_prefix(&self.says[..])? {
            &[times] => Some(times),
            _ => None,
        }
    }

    fn note(&self, times: u8) -> std::io::Result<()> {
        std::fs::write(&self.seen, [&self.says[..], &[times]].concat())
    }

    /// Whether AMD's files were emptied since the last name was written down: if so, how many times in a row it was, this one with them. If they are there
    /// still, that is noted, and the next time is the first again.
    fn lost(&self) -> Option<u8> {
        let (amds, marked) = (self.amds.as_ref()?, self.marked()?);
        let made = amds.made().inspect_err(|why| tracing::info!(%why, "PC renderer: the files of AMD's shader cache cannot be looked at")).ok()?;
        let noted = self.noted();
        match judge(&made, marked, SystemTime::now(), noted.is_some()) {
            Held::There => {
                if noted != Some(0) && let Err(why) = self.note(0) {
                    tracing::warn!(%why, "PC renderer: that AMD's shader cache is there could not be written down");
                }
                None
            }
            Held::Gone(why) if noted.is_some_and(|times| times >= IN_A_ROW) => {
                tracing::warn!(why, "PC renderer: AMD's shader cache was emptied since the pipelines were finished, as at the last {IN_A_ROW} starts: they are not checked again because of that");
                None
            }
            Held::Gone(why) => {
                tracing::warn!(why, "PC renderer: AMD's shader cache was emptied since the pipelines were finished (LARP_PC_DRIVER_EPOCH=0: not looked at)");
                Some(noted.unwrap_or(0) + 1)
            }
            Held::Unknown => None,
        }
    }

    /// Nothing is missing now. For a start that finds none of AMD's files it is written down whether there were some.
    fn sees(&self) {
        let Some(Ok(made)) = self.amds.as_ref().map(Amds::made) else { return };
        let done = match (made.is_empty(), self.noted()) {
            (true, Some(_)) => std::fs::remove_file(&self.seen),
            (false, None) => self.note(0),
            _ => Ok(()),
        };
        if let Err(why) = done {
            tracing::warn!(%why, "PC renderer: whether AMD's shader cache is there could not be written down");
        }
    }

    /// For the process that compiles, before it opens the names: if they are not to be trusted, there are none. Whether that was so.
    pub(super) fn settle(&self) -> bool {
        let (told, missed, lost) = (self.stands(&self.stale), self.missed(), self.lost());
        if !told && lost.is_none() {
            if missed.is_empty() {
                return false;
            }
            let done = self.forget(&missed);
            match &done {
                Ok(()) => tracing::info!("PC renderer: {} pipelines the driver shader cache dropped again are rebuilt, the others are left as they are", missed.len()),
                Err(why) => tracing::warn!(%why, "PC renderer: the pipelines the driver shader cache dropped again could not be taken off the record: the next start tries again"),
            }
            return done.is_ok();
        }
        // (First that it was done: whatever fails behind this, no start does it again and again.)
        let noted = lost.map_or(Ok(()), |times| self.note(times));
        let renamed = noted.and_then(|()| {
            if !told {
                return Ok(());
            }
            let times = self.done().map_or(0, |(times, _)| times).saturating_add(1);
            std::fs::rename(&self.stale, &self.repaired)?;
            std::fs::write(&self.repaired, [&self.says[..], &[times]].concat())
        });
        let done = renamed.and_then(|()| match std::fs::remove_file(&self.finished) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        });
        if done.is_ok() {
            // (All are gone through: those are among them.)
            self.no_longer_missed();
        }
        match &done {
            Ok(()) => tracing::info!("PC renderer: the driver shader cache had dropped precompiled entries: every pipeline is looked up there once more, and only what is missing is rebuilt"),
            Err(why) => tracing::warn!(%why, "PC renderer: the record of finished pipelines could not be reset, the driver shader cache is not repaired"),
        }
        done.is_ok()
    }
}

/// How long the writer waits for more to come before it writes down what was missed, and before it tries again what failed.
const GATHER: Duration = Duration::from_secs(2);
const RETRY: Duration = Duration::from_secs(30);

/// Writes down what was missed: [`Mark::misses`], but in tests.
type Put = Box<dyn Fn(&Mark, &[Name]) -> std::io::Result<()> + Send + Sync>;

/// Counts, while the game runs, what was to be finished and was not.
///
/// The threads that say so come from behind a draw, so all they do is put a name on a list. Files are written by a thread of its own, which begins with
/// the first list there is to write: it gathers what comes within [`GATHER`] and holds the list only to copy it. As it is the only one that writes, what
/// it did last is the newest: a list of 256 never comes behind the word that there were too many.
struct Watch {
    mark: Mark,
    /// What an earlier run missed and no start could take off the record yet.
    before: Vec<Name>,
    seen: Mutex<Seen>,
    news: Condvar,
    put: Put,
    gather: Duration,
    retry: Duration,
}

#[derive(Default)]
struct Seen {
    /// Which were slow in this run.
    slow: Vec<Name>,
    /// They are written down by name.
    listed: bool,
    /// Some are not written down yet.
    fresh: bool,
    /// There were too many, and that is written down.
    over: bool,
    /// The writer is there.
    writes: bool,
    /// The game ends.
    ends: bool,
}

impl Watch {
    fn new(mark: Mark) -> Arc<Watch> {
        Self::with(mark, GATHER, RETRY, Box::new(Mark::misses))
    }

    fn with(mark: Mark, gather: Duration, retry: Duration, put: Put) -> Arc<Watch> {
        let before = mark.missed();
        Arc::new(Watch { mark, before, seen: Mutex::default(), news: Condvar::new(), put, gather, retry })
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A draw waited for the pipeline `name` from disk, and its thread was at work for `work`.
    fn loaded(self: &Arc<Self>, name: Name, work: Duration) {
        if work < SLOW {
            return;
        }
        let mut seen = self.seen();
        if seen.slow.len() > FEW || seen.slow.contains(&name) {
            return;
        }
        seen.slow.push(name);
        if seen.listed {
            seen.fresh = true;
            self.news.notify_all();
        }
        let many = seen.slow.len() == MANY as usize;
        drop(seen);
        // (One thread alone gets here. What others add meanwhile is on the list by the time it is written.)
        if many && !self.looks_at_all() {
            self.lists();
        }
    }

    /// With so many missed: whether the next start is to go through all names, for it was never done or is a while ago.
    fn looks_at_all(&self) -> bool {
        let what = format!("{MANY} pipelines recorded as finished each took the driver {} ms or more to rebuild: the driver shader cache dropped precompiled entries", SLOW.as_millis());
        match may_repair(self.mark.done(), SystemTime::now()) {
            Repair::Spent => tracing::warn!("PC renderer: {what}, although all were checked {REPAIRS} times. The next start rebuilds the ones this run misses (LARP_PC_STALE_CACHE_REPAIR=0: not)"),
            Repair::Cooling(left) => tracing::warn!("PC renderer: {what}. All were checked lately, and are not for another {} min: the next start rebuilds the ones this run misses (LARP_PC_STALE_CACHE_REPAIR=0: not)", left.as_secs().div_ceil(60)),
            Repair::Now => {
                match std::fs::write(&self.mark.stale, &self.mark.says) {
                    Err(why) => tracing::warn!(%why, "PC renderer: {what}, and that could not be written down for the next start"),
                    Ok(()) => tracing::warn!("PC renderer: {what}. The next start checks them all and rebuilds only what is missing (LARP_PC_STALE_CACHE_REPAIR=0: not)"),
                }
                return true;
            }
        }
        false
    }

    /// From here on what is missed is written down by name.
    fn lists(self: &Arc<Self>) {
        let mut seen = self.seen();
        (seen.listed, seen.fresh, seen.writes) = (true, true, true);
        drop(seen);
        let of = self.clone();
        if let Err(why) = std::thread::Builder::new().name("pc-missed".into()).spawn(move || of.write()) {
            tracing::warn!(%why, "PC renderer: the pipelines the driver shader cache dropped again cannot be written down for the next start");
            self.seen().writes = false;
            self.news.notify_all();
        }
    }

    /// The writer's thread.
    fn write(&self) {
        let mut said = false;
        let mut seen = self.seen();
        loop {
            seen = self.news.wait_while(seen, |seen| !seen.fresh && !seen.ends).unwrap_or_else(PoisonError::into_inner);
            if !seen.fresh {
                break;
            }
            seen = self.waits(seen, self.gather, |seen| seen.slow.len() > FEW);
            seen.fresh = false;
            let (last, mut names) = (seen.ends, seen.slow.clone());
            drop(seen);
            let run = names.len();
            names.extend(self.before.iter().filter(|name| !names[..run].contains(name)).copied().collect::<Vec<_>>());
            let over = names.len() > FEW;
            let done = (self.put)(&self.mark, &names);
            seen = self.seen();
            match done {
                Ok(()) if over => {
                    seen.over = true;
                    tracing::warn!("PC renderer: the driver shader cache dropped more than {FEW} precompiled entries again. They are not rebuilt before the next play: it would not keep them");
                    break;
                }
                Ok(()) => {}
                Err(why) => {
                    if !std::mem::replace(&mut said, true) {
                        tracing::warn!(%why, "PC renderer: the pipelines the driver shader cache dropped again could not be written down for the next start yet");
                    }
                    seen.fresh = true;
                    if last {
                        break;
                    }
                    seen = self.waits(seen, self.retry, |_| false);
                }
            }
        }
        seen.writes = false;
        drop(seen);
        self.news.notify_all();
    }

    /// Waits so long, but not past the end of the game.
    fn waits<'a>(&self, seen: MutexGuard<'a, Seen>, time: Duration, enough: impl Fn(&Seen) -> bool) -> MutexGuard<'a, Seen> {
        self.news.wait_timeout_while(seen, time, |seen| !seen.ends && !enough(seen)).unwrap_or_else(PoisonError::into_inner).0
    }

    /// The game ends: what is not written down yet is now. Whether all of it is.
    fn ends(&self) -> bool {
        let mut seen = self.seen();
        seen.ends = true;
        self.news.notify_all();
        let seen = self.news.wait_while(seen, |seen| seen.writes).unwrap_or_else(PoisonError::into_inner);
        seen.over || !seen.fresh
    }
}

static WATCH: OnceLock<Arc<Watch>> = OnceLock::new();

/// Nothing is missing by what is written down, so what is slow from now on was lost.
pub(super) fn watch(mark: Mark) {
    if repairs() {
        mark.sees();
        let _ = WATCH.set(Watch::new(mark));
    }
}

/// See [`Watch::loaded`].
pub(super) fn loaded(name: Name, work: Duration) {
    if let Some(watch) = WATCH.get() {
        watch.loaded(name, work);
    }
}

/// See [`Watch::ends`].
pub(super) fn ends() {
    if let Some(watch) = WATCH.get() {
        watch.ends();
    }
}

impl Drop for Finished {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::compiled::tests::folder;

    #[test]
    fn pages_and_the_last_partial_page_survive_reopen_and_torn_names() {
        for fast in [false, true] {
            let at = folder(if fast { "finished-buffered" } else { "finished-direct" });
            std::fs::create_dir_all(&at).unwrap();
            let place = Place { name: "test".into(), made: 99, bytes: 0 };
            let open = || Finished::open_with(&at, &[5; HEAD], &place, fast).unwrap();
            let file = at.join("finished-test.bin");
            let len = || std::fs::metadata(&file).unwrap().len() as usize - TAG.len() - HEAD - 8;
            let cache = open();
            let page = (BUFFER / EACH) as Name;
            assert_eq!((BUFFER, page), (65_536, 4096));
            for n in 0..page - 1 {
                cache.add(n);
                assert!(cache.has(n));
            }
            assert_eq!(len(), if fast { 0 } else { BUFFER - EACH });
            cache.add(page - 1);
            assert_eq!(len(), BUFFER);
            cache.add(page);
            cache.add(page);
            drop(cache);
            assert_eq!(len(), BUFFER + EACH);
            OpenOptions::new().append(true).open(&file).unwrap().write_all(&[7; EACH - 1]).unwrap();
            let cache = open();
            assert_eq!(len(), BUFFER + EACH);
            assert!((0..=page).all(|n| cache.has(n)));
            cache.add(page + 1);
            assert!(cache.flush());
            assert_eq!(len(), BUFFER + 2 * EACH);
            drop(cache);
            let cache = open();
            assert!((0..=page + 1).all(|n| cache.has(n)));
            drop(cache);
            let bytes = std::fs::read(&file).unwrap();
            let names = &bytes[TAG.len() + HEAD + 8..];
            assert!(names.chunks_exact(EACH).enumerate().all(|(i, name)| name == (i as Name).to_le_bytes()));
            std::fs::remove_dir_all(at).unwrap();
        }
    }

    /// What a card of NVIDIA's has its files begin with.
    fn nvidias() -> [u8; HEAD] {
        let mut head = [1; HEAD];
        head[8..12].copy_from_slice(&crate::render::driver_profile::NVIDIA.to_le_bytes());
        head
    }

    #[test]
    fn only_a_file_that_cannot_have_it_is_taken_for_one_that_did_not_grow() {
        const MIB: u64 = 1 << 20;
        // The report's: 92,811 pipelines, and the file as it was made.
        assert_eq!(can_have(4096, 92_811), Some(false));
        // Whole ones.
        assert_eq!([(982_000_000, 92_811), (342 * MIB, 121_211), (1024 * MIB, 111_426)].map(|(bytes, names)| can_have(bytes, names)), [Some(true); 3]);
        // A few may all be in the journal still.
        assert_eq!([0, 1, TELLING - 1].map(|names| can_have(4096, names)), [None; 3]);
        assert_eq!([TELLING * LEAST, TELLING * LEAST - 1].map(|bytes| can_have(bytes, TELLING)), [Some(true), Some(false)]);
        assert_eq!(can_have(u64::MAX - 1, u64::MAX), Some(false), "no number is too large");
    }

    #[test]
    fn names_windows_has_nothing_of_go_and_are_made_once_more() {
        let at = stale_folder("finished-ungrown");
        let place = |made| Place { name: "a".into(), made, bytes: 4096 };
        let mark = |made| Mark::new(&at, &nvidias(), &place(made));
        let prepares = |made| {
            let names = Finished::open(&at, &nvidias(), &place(made)).unwrap();
            (0..TELLING as Name).for_each(|n| names.add(n));
        };
        assert_eq!(mark(5).bears_out(4096), None, "nothing was finished yet");
        prepares(5);
        assert_eq!([4096, 64 << 20].map(|bytes| mark(5).bears_out(bytes)), [Some(false), Some(true)]);
        // Names of another of Windows' files, or of another maker's card, are not held against this one.
        assert_eq!(mark(6).bears_out(4096), None);
        let other = [1; HEAD];
        let names = Finished::open(&at, &other, &Place { name: "b".into(), ..place(5) }).unwrap();
        (0..TELLING as Name).for_each(|n| names.add(n));
        drop(names);
        assert_eq!(Mark::new(&at, &other, &Place { name: "b".into(), ..place(5) }).bears_out(4096), None);
        assert!(mark(5).ungrown().unwrap(), "the first time");
        assert!(!Finished::open(&at, &nvidias(), &place(5)).unwrap().has(7));
        prepares(5);
        assert!(!mark(5).ungrown().unwrap(), "it did not help");
        // It did after all, or Windows has another file: then it is the first time again.
        mark(5).grown();
        assert!(mark(5).ungrown().unwrap() && mark(6).ungrown().unwrap());
        std::fs::remove_dir_all(at).unwrap();
    }

    /// Nothing that was written down before the second device went is trusted, and it is so once.
    #[test]
    fn what_earlier_versions_wrote_down_is_begun_anew_once() {
        let at = stale_folder("finished-versions");
        let (head, place) = (nvidias(), Place { name: "a".into(), made: 5, bytes: 4096 });
        let begins = |tag: &[u8]| [tag, &head, &place.made.to_le_bytes()].concat();
        let open = || Finished::open(&at, &head, &place).unwrap();
        for tag in [b"HPCDONE1", b"HPCDONE2"] {
            std::fs::write(at.join("finished-a.bin"), [&begins(tag)[..], &7u128.to_le_bytes()].concat()).unwrap();
            assert!(Mark::new(&at, &head, &place).marked().is_none());
            assert!(!open().has(7));
            open().add(8);
            assert!(open().has(8), "what is finished from here on stays");
        }
        for name in ["stale-a.bin", "repaired-a.bin", "ungrown-a.bin"] {
            std::fs::write(at.join(name), begins(b"HPCSTAL1")).unwrap();
        }
        let mark = Mark::new(&at, &head, &place);
        assert!(!mark.is_stale() && !mark.settle() && !mark.stands(&mark.repaired) && open().has(8));
        assert!(mark.ungrown().unwrap(), "nor does an old mark use up the one time");
        std::fs::remove_dir_all(at).unwrap();
    }

    fn stale_folder(name: &str) -> PathBuf {
        let at = folder(name);
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    /// What waits of the reports' healthy runs were like. None of it may cost anybody a look at 120,000 pipelines.
    #[test]
    fn a_healthy_cache_is_never_gone_through_again() {
        let at = stale_folder("finished-healthy");
        let place = Place { name: "a".into(), made: 5, bytes: 0 };
        let mark = || Mark::new(&at, &[1; HEAD], &place);
        let names = Finished::open(&at, &[1; HEAD], &place).unwrap();
        (0..100).for_each(|n| names.add(n));
        drop(names);
        let watch = Watch::new(mark());
        // From disk in no time, many times over; slower, on a slow processor; and now and then one that takes long.
        (0..100_000).for_each(|n| watch.loaded(n, Duration::from_millis(2)));
        (0..1000).for_each(|n| watch.loaded(n, Duration::from_micros(49_999)));
        (1..MANY).for_each(|n| watch.loaded(n.into(), Duration::from_millis(900)));
        // (The same one again is no other one.)
        (0..40).for_each(|_| watch.loaded(1, Duration::from_millis(900)));
        assert!(watch.ends());
        assert!(!mark().is_stale() && !mark().settle());
        let names = Finished::open(&at, &[1; HEAD], &place).unwrap();
        assert!((0..100).all(|n| names.has(n)));
        drop(names);
        assert_eq!(std::fs::read_dir(&at).unwrap().count(), 1, "nothing else was written");
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn what_windows_lost_is_looked_for_again_only_after_a_while() {
        let at = stale_folder("finished-stale");
        let place = |name: &str, made| Place { name: name.into(), made, bytes: 0 };
        let (here, other) = (place("a", 5), place("b", 5));
        let mark = |place: &Place| Mark::new(&at, &[1; HEAD], place);
        let open = |place: &Place| Finished::open(&at, &[1; HEAD], place).unwrap();
        let slow = |place: &Place| {
            let watch = Watch::new(mark(place));
            (0..40).for_each(|n| watch.loaded(n, Duration::from_millis(100)));
            assert!(watch.ends());
        };
        open(&here).add(7);
        open(&other).add(7);
        slow(&here);
        assert!(mark(&here).is_stale() && open(&here).has(7), "the game itself takes nothing back");
        // Another program's, another driver's, or a new file of Windows' are not meant.
        assert!(!mark(&other).settle() && !mark(&place("a", 6)).settle() && !Mark::new(&at, &[2; HEAD], &here).settle());
        assert!(mark(&here).settle());
        assert!(!open(&here).has(7) && open(&other).has(7));
        // Broken off and gone on with, what is done by then stays.
        open(&here).add(8);
        assert!(!mark(&here).settle() && open(&here).has(8));
        // Soon after only those go, and the others are not looked at a second time.
        let few = || {
            (0..60).for_each(|n| open(&here).add(n));
            slow(&here);
            assert!(mark(&here).is_stale() && !mark(&other).is_stale() && open(&here).has(7));
            let done = mark(&here).done();
            assert!(mark(&here).settle());
            assert!((0..40).all(|n| !open(&here).has(n)) && (40..60).all(|n| open(&here).has(n)));
            assert!(!mark(&here).is_stale() && !mark(&here).settle(), "once for each run that missed some");
            assert_eq!(mark(&here).done(), done, "that is not one of the times all are looked at");
        };
        few();
        // Later it is done again, [`REPAIRS`] times in all.
        let repaired = at.join("repaired-a.bin");
        let later = || Pc::age(&repaired, 25);
        for times in 2..=REPAIRS {
            later();
            slow(&here);
            assert!(mark(&here).settle());
            assert_eq!(mark(&here).done().unwrap().0, times);
            open(&here).add(7);
        }
        later();
        few();
        // What an earlier version wrote counts as once.
        std::fs::write(&repaired, &mark(&here).says).unwrap();
        assert_eq!(mark(&here).done().unwrap().0, 1);
        few();
        later();
        slow(&here);
        assert!(mark(&here).is_stale() && mark(&here).missed().is_empty(), "all of them");
        // Windows has another file: what was done for the old one does not count.
        slow(&place("a", 6));
        assert!(mark(&place("a", 6)).settle());
        assert_eq!(mark(&place("a", 6)).done().unwrap().0, 1);
        std::fs::remove_dir_all(at).unwrap();
    }

    /// A PC where all names were gone through lately, so what is missed is written down by name.
    struct Lately {
        at: PathBuf,
        place: Place,
    }

    const LONG: Duration = Duration::from_secs(3600);

    impl Lately {
        fn new(name: &str) -> Lately {
            let pc = Lately { at: stale_folder(name), place: Place { name: "a".into(), made: 5, bytes: 0 } };
            std::fs::write(pc.at.join("repaired-a.bin"), [&pc.mark().says[..], &[1]].concat()).unwrap();
            (0..300).for_each(|n| pc.names().add(n));
            pc
        }
        fn mark(&self) -> Mark {
            Mark { amds: None, ..Mark::new(&self.at, &[1; HEAD], &self.place) }
        }
        fn names(&self) -> Finished {
            Finished::open(&self.at, &[1; HEAD], &self.place).unwrap()
        }
        fn watch(&self, gather: Duration, retry: Duration) -> Arc<Watch> {
            Watch::with(self.mark(), gather, retry, Box::new(Mark::misses))
        }
        fn missed(&self) -> Vec<Name> {
            let mut names = self.mark().missed();
            names.sort_unstable();
            names
        }
        /// Waits for what another thread is about to do.
        fn soon(what: impl Fn() -> bool) {
            let began = std::time::Instant::now();
            while !what() {
                assert!(began.elapsed() < Duration::from_secs(20), "it never came");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    #[test]
    fn from_six_to_256_are_made_again_and_no_more() {
        let pc = Lately::new("missed-limits");
        let few = FEW as Name;
        for (missed, kept) in [(5, 0), (6, 6), (7, 7), (few - 1, few - 1), (few, few), (few + 1, 0), (few + 50, 0)] {
            let watch = pc.watch(Duration::ZERO, LONG);
            (0..missed).for_each(|n| watch.loaded(n, SLOW));
            assert!(watch.ends());
            assert_eq!(pc.missed(), (0..kept).collect::<Vec<_>>(), "{missed} were missed");
            assert_eq!(pc.mark().is_stale(), kept != 0);
            pc.mark().no_longer_missed();
        }
        std::fs::remove_dir_all(&pc.at).unwrap();
    }

    #[test]
    fn misses_are_gathered_and_the_last_ones_are_written_at_the_end() {
        let pc = Lately::new("missed-gathered");
        let writes = Arc::new(Mutex::new(Vec::new()));
        let put = {
            let writes = writes.clone();
            Box::new(move |mark: &Mark, names: &[Name]| {
                writes.lock().unwrap().push(names.len());
                mark.misses(names)
            })
        };
        let watch = Watch::with(pc.mark(), LONG, LONG, put);
        (0..200).for_each(|n| watch.loaded(n, SLOW));
        assert!(writes.lock().unwrap().is_empty() && pc.missed().is_empty(), "no file for each of them");
        assert!(watch.ends());
        assert_eq!(*writes.lock().unwrap(), [200]);
        assert_eq!(pc.missed(), (0..200).collect::<Vec<_>>());
        // And without an end, soon after.
        pc.mark().no_longer_missed();
        let watch = pc.watch(Duration::from_millis(5), LONG);
        (0..6).for_each(|n| watch.loaded(n, SLOW));
        Lately::soon(|| pc.missed().len() == 6);
        watch.loaded(6, SLOW);
        Lately::soon(|| pc.missed().len() == 7);
        assert!(watch.ends());
        std::fs::remove_dir_all(&pc.at).unwrap();
    }

    #[test]
    fn nobody_waits_for_the_file_and_an_old_list_never_comes_last() {
        let pc = Lately::new("missed-slow-disk");
        let (began, begins) = std::sync::mpsc::channel();
        let (go, goes) = std::sync::mpsc::channel::<()>();
        let (began, goes) = (Mutex::new(began), Mutex::new(goes));
        let put = Box::new(move |mark: &Mark, names: &[Name]| {
            began.lock().unwrap().send(names.len()).unwrap();
            goes.lock().unwrap().recv().unwrap();
            mark.misses(names)
        });
        let watch = Watch::with(pc.mark(), Duration::ZERO, LONG, put);
        (0..MANY.into()).for_each(|n| watch.loaded(n, SLOW));
        assert!(begins.recv_timeout(Duration::from_secs(20)).unwrap() >= MANY as usize);
        // The disk is at it, and eight threads miss more meanwhile, too many in the end.
        std::thread::scope(|threads| {
            (0..8).for_each(|t| {
                let watch = &watch;
                threads.spawn(move || (0..40).for_each(|n| watch.loaded(1000 + 40 * t + n, SLOW)));
            });
        });
        assert_eq!(watch.seen().slow.len(), FEW + 1);
        go.send(()).unwrap();
        go.send(()).unwrap();
        assert!(watch.ends());
        assert_eq!(begins.try_iter().collect::<Vec<_>>(), [FEW + 1]);
        assert!(pc.missed().is_empty() && !pc.mark().is_stale());
        std::fs::remove_dir_all(&pc.at).unwrap();
    }

    #[test]
    fn many_threads_lose_none() {
        let pc = Lately::new("missed-threads");
        let watch = pc.watch(Duration::ZERO, LONG);
        std::thread::scope(|threads| {
            (0..8).for_each(|t| {
                let watch = &watch;
                threads.spawn(move || (0..FEW as Name).filter(|n| n % 8 == t || n % 5 == 0).for_each(|n| watch.loaded(n, SLOW)));
            });
        });
        assert!(watch.ends());
        assert_eq!(pc.missed(), (0..FEW as Name).collect::<Vec<_>>());
        std::fs::remove_dir_all(&pc.at).unwrap();
    }

    #[test]
    fn a_list_that_cannot_be_written_is_tried_again() {
        let pc = Lately::new("missed-not-written");
        // (Nobody can write to a file where a folder is.)
        let taken = pc.at.join("missed-a.new");
        std::fs::create_dir(&taken).unwrap();
        let watch = pc.watch(Duration::ZERO, Duration::from_millis(5));
        (0..10).for_each(|n| watch.loaded(n, SLOW));
        std::thread::sleep(Duration::from_millis(50));
        assert!(pc.missed().is_empty());
        std::fs::remove_dir(&taken).unwrap();
        Lately::soon(|| pc.missed().len() == 10);
        assert!(watch.ends());
        // At the end it is tried once more, and nobody waits for ever.
        std::fs::create_dir(&taken).unwrap();
        let watch = pc.watch(Duration::ZERO, LONG);
        (20..30).for_each(|n| watch.loaded(n, SLOW));
        assert!(!watch.ends());
        assert_eq!(pc.missed(), (0..10).collect::<Vec<_>>(), "the older list is whole");
        std::fs::remove_dir_all(&pc.at).unwrap();
    }

    #[test]
    fn the_list_stays_until_the_names_are_replaced() {
        let pc = Lately::new("missed-not-settled");
        pc.mark().misses(&[1, 2, 3]).unwrap();
        let file = pc.at.join("finished-a.bin");
        let before = std::fs::read(&file).unwrap();
        let taken = pc.at.join("finished-a.new");
        std::fs::create_dir(&taken).unwrap();
        for _ in 0..2 {
            assert!(!pc.mark().settle());
            assert!(pc.mark().is_stale() && pc.missed() == [1, 2, 3] && std::fs::read(&file).unwrap() == before);
        }
        // What a run misses meanwhile comes to them.
        let watch = pc.watch(Duration::ZERO, LONG);
        (3..9).for_each(|n| watch.loaded(n, SLOW));
        assert!(watch.ends());
        assert_eq!(pc.missed(), (1..9).collect::<Vec<_>>());
        std::fs::remove_dir(&taken).unwrap();
        assert!(pc.mark().settle() && !pc.mark().is_stale() && !pc.mark().settle());
        let names = pc.names();
        assert!((0..300).all(|n| names.has(n) != (1..9).contains(&n)));
        drop(names);
        assert!(!pc.at.join("missed-a.bin").exists() && !taken.exists());
        // With the names all gone there is nothing to take out of them.
        pc.mark().misses(&[1]).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(pc.mark().settle() && !pc.mark().is_stale() && !file.exists());
        std::fs::remove_dir_all(&pc.at).unwrap();
    }

    #[test]
    fn the_list_stays_too_where_all_names_cannot_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let pc = Lately::new("missed-all");
        pc.mark().misses(&[1, 2, 3]).unwrap();
        std::fs::write(pc.at.join("stale-a.bin"), &pc.mark().says).unwrap();
        // (Open, and not to be deleted by anybody meanwhile.)
        let held = OpenOptions::new().read(true).share_mode(3).open(pc.at.join("finished-a.bin")).unwrap();
        assert!(!pc.mark().settle());
        assert_eq!(pc.missed(), [1, 2, 3]);
        drop(held);
        assert!(pc.mark().settle() && pc.names().has(0) && !pc.names().has(1) && pc.missed().is_empty());
        std::fs::write(pc.at.join("stale-a.bin"), &pc.mark().says).unwrap();
        pc.mark().misses(&[4]).unwrap();
        assert!(pc.mark().settle() && !pc.names().has(0) && !pc.mark().is_stale());
        std::fs::remove_dir_all(&pc.at).unwrap();
    }

    #[test]
    fn a_repair_waits_out_the_cooldown_and_ends() {
        let now = SystemTime::UNIX_EPOCH + 100 * COOLDOWN;
        let second = Duration::from_secs(1);
        assert_eq!(may_repair(None, now), Repair::Now);
        for times in 1..REPAIRS {
            assert_eq!(may_repair(Some((times, now)), now), Repair::Cooling(COOLDOWN));
            assert_eq!(may_repair(Some((times, now - COOLDOWN + second)), now), Repair::Cooling(second));
            assert_eq!(may_repair(Some((times, now - COOLDOWN)), now), Repair::Now);
            assert_eq!(may_repair(Some((times, now + second)), now), Repair::Cooling(COOLDOWN), "the clock was set back");
        }
        for times in [REPAIRS, u8::MAX] {
            assert_eq!(may_repair(Some((times, SystemTime::UNIX_EPOCH)), now), Repair::Spent);
        }
    }

    /// An AMD PC of a test's own: the files of the driver and ours, each as old as is said (in hours).
    struct Pc {
        at: PathBuf,
        head: [u8; HEAD],
        place: Place,
    }

    impl Pc {
        const PROGRAM: &str = "tequila.exe";

        /// Prepared `names` hours ago.
        fn new(name: &str) -> Pc {
            let at = stale_folder(name);
            std::fs::create_dir_all(at.join("pc")).unwrap();
            Pc { at, head: [1; HEAD], place: Place { name: "a".into(), made: 5, bytes: 0 } }
        }

        fn driver(&self) -> PathBuf {
            self.at.join("AMD").join("DxcCache")
        }

        fn age(file: &Path, hours: u64) {
            use std::os::windows::fs::FileTimesExt;
            let then = SystemTime::now() - Duration::from_secs(hours * 3600);
            OpenOptions::new().write(true).open(file).unwrap().set_times(std::fs::FileTimes::new().set_created(then).set_modified(then)).unwrap();
        }

        /// The driver makes a file, or it was made so long ago.
        fn makes(&self, name: &str, hours: u64) {
            std::fs::create_dir_all(self.driver()).unwrap();
            let file = self.driver().join(name);
            std::fs::write(&file, name).unwrap();
            Self::age(&file, hours);
        }

        fn names(&self) -> Finished {
            Finished::open(&self.at.join("pc"), &self.head, &self.place).unwrap()
        }

        /// Everything was compiled so long ago.
        fn prepares(&self, hours: u64) {
            let names = self.names();
            (0..100).for_each(|n| names.add(n));
            drop(names);
            Self::age(&self.at.join("pc").join("finished-a.bin"), hours);
        }

        fn mark(&self) -> Mark {
            Mark { amds: Some(Amds::of(&self.at, Self::PROGRAM.as_ref())), ..Mark::new(&self.at.join("pc"), &self.head, &self.place) }
        }

        /// A start of the game that finds everything there; then, or else, what the process that compiles makes of the names. Whether it does it all again.
        fn starts(&self) -> bool {
            if !self.mark().is_stale() {
                self.mark().sees();
                return false;
            }
            assert!(self.names().has(7), "the game itself takes nothing back");
            assert!(self.mark().settle(), "both go by the same");
            assert!(!self.names().has(7));
            true
        }

        /// Everything in the driver's folder, with what is in it and its time.
        fn drivers(&self) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
            let files = std::fs::read_dir(self.driver()).into_iter().flatten().flatten();
            let mut all: Vec<_> = files.map(|f| (f.path(), std::fs::read(f.path()).unwrap(), f.metadata().unwrap().modified().unwrap())).collect();
            all.sort();
            all
        }
    }

    const OLD: &str = "34b286d2.baa89345.71efbc0e.f38ae44d.0.parc";
    const NEXT: &str = "34b286d2.baa89345.71efbc0e.f38ae44d.1.parc";

    #[test]
    fn only_a_sure_sign_says_that_amds_files_are_others() {
        let at = |hour: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(hour * 3600);
        let (marked, now) = (at(10), at(20));
        for seen in [false, true] {
            assert_eq!(judge(&[at(9), at(9)], marked, now, seen), Held::There);
            assert_eq!(judge(&[at(10)], marked, now, seen), Held::There, "the same moment");
            assert_eq!(judge(&[at(12), at(9)], marked, now, seen), Held::There, "one more file, or one of the old ones less");
            assert!(matches!(judge(&[at(12), at(11)], marked, now, seen), Held::Gone(_)));
            assert_eq!(judge(&[at(21)], marked, now, seen), Held::Unknown, "a file of tomorrow");
            assert_eq!(judge(&[at(12)], at(21), now, seen), Held::Unknown, "names of tomorrow");
        }
        assert!(matches!(judge(&[], marked, now, true), Held::Gone(_)));
        assert_eq!(judge(&[], marked, now, false), Held::Unknown, "a driver that keeps them elsewhere");
    }

    #[test]
    fn an_emptied_amd_cache_is_filled_again_once_and_its_files_are_left_alone() {
        let pc = Pc::new("amd-emptied");
        pc.makes(OLD, 50);
        pc.prepares(40);
        for _ in 0..3 {
            let before = pc.drivers();
            assert!(!pc.starts() && pc.names().has(7));
            assert_eq!(pc.drivers(), before);
        }
        // As the driver's settings do it: the folder goes, and the next program that opens the card makes new files.
        std::fs::remove_dir_all(pc.driver()).unwrap();
        pc.makes(OLD, 1);
        let before = pc.drivers();
        assert!(pc.starts());
        assert_eq!(pc.drivers(), before, "only looked at");
        // Broken off and gone on with, what is done by then stays.
        pc.names().add(8);
        assert!(!pc.mark().settle() && pc.names().has(8));
        pc.prepares(0);
        assert!(!pc.starts() && !pc.starts() && pc.names().has(7));
        assert_eq!(pc.mark().noted(), Some(0));
        std::fs::remove_dir_all(pc.at).unwrap();
    }

    #[test]
    fn only_a_new_name_is_a_later_time() {
        let pc = Pc::new("amd-time");
        pc.prepares(40);
        let marked = || pc.mark().marked().unwrap();
        let before = marked();
        assert!(pc.names().has(7) && pc.names().flush());
        pc.names().add(7);
        assert_eq!(marked(), before, "opened, looked into, and told what it knows");
        pc.names().add(1000);
        assert!(marked() > before);
        std::fs::remove_dir_all(pc.at).unwrap();
    }

    #[test]
    fn amds_files_that_are_only_gone_are_missed_by_who_saw_some() {
        let pc = Pc::new("amd-gone");
        pc.prepares(40);
        assert!(!pc.starts(), "none, and none was ever seen");
        pc.makes("565e3a98.a.0.parc", 50);
        assert!(!pc.starts(), "another program's");
        pc.makes(OLD, 50);
        assert!(!pc.starts());
        std::fs::remove_file(pc.driver().join(OLD)).unwrap();
        assert!(pc.starts());
        // A driver that makes none any more: it is not done at every start.
        pc.prepares(0);
        pc.mark().sees();
        assert!(!pc.starts() && !pc.starts());
        std::fs::remove_dir_all(pc.at).unwrap();
    }

    #[test]
    fn what_amds_driver_does_of_its_own_accord_is_no_loss() {
        let pc = Pc::new("amd-pruned");
        pc.makes(OLD, 60);
        pc.makes(NEXT, 50);
        pc.prepares(40);
        assert!(!pc.starts());
        // It begins one more file, and lets go of the oldest.
        pc.makes("34b286d2.baa89345.71efbc0e.f38ae44d.2.parc", 2);
        assert!(!pc.starts());
        std::fs::remove_file(pc.driver().join(OLD)).unwrap();
        assert!(!pc.starts());
        // The last one that is as old as the names goes, too.
        std::fs::remove_file(pc.driver().join(NEXT)).unwrap();
        assert!(pc.starts());
        std::fs::remove_dir_all(pc.at).unwrap();
    }

    #[test]
    fn a_driver_that_begins_anew_at_every_start_does_not_have_it_done_every_time() {
        let pc = Pc::new("amd-always");
        pc.makes(OLD, 50);
        pc.prepares(40);
        assert!(!pc.starts());
        let anew = || {
            // (Its file is made after the names, as at every start.)
            pc.prepares(3);
            pc.makes(OLD, 1);
            pc.starts()
        };
        assert_eq!([(); 5].map(|()| anew()), [true, true, false, false, false]);
        // It held once: from there on it counts anew.
        pc.prepares(0);
        assert!(!pc.starts());
        assert!(anew());
        std::fs::remove_dir_all(pc.at).unwrap();
    }

    #[test]
    fn amds_files_say_nothing_of_other_names_and_nothing_where_they_cannot_be_read() {
        let pc = Pc::new("amd-others");
        pc.makes(OLD, 1);
        assert!(!pc.starts(), "nothing was finished yet");
        pc.prepares(40);
        // Names of another card or driver, or of another file of Windows': they do not count anyway.
        let other = |head, made| Mark { amds: pc.mark().amds, ..Mark::new(&pc.at.join("pc"), &[head; HEAD], &Place { made, ..pc.place.clone() }) };
        assert!(!other(2, 5).is_stale() && !other(1, 6).is_stale() && !other(2, 5).settle());
        // With the switch off, and on every other card.
        let off = Mark { amds: None, ..pc.mark() };
        assert!(!off.is_stale() && !off.settle() && pc.names().has(7));
        assert!(pc.mark().is_stale());
        std::fs::remove_dir_all(pc.driver()).unwrap();
        std::fs::write(pc.driver(), "no folder").unwrap();
        assert!(!pc.starts() && pc.names().has(7));
        std::fs::remove_dir_all(pc.at).unwrap();
    }

    /// Both signs at once are one look through the names, and each is written off.
    #[test]
    fn what_windows_and_amd_lost_is_gone_through_together() {
        let pc = Pc::new("amd-both");
        pc.prepares(40);
        pc.makes(OLD, 1);
        let watch = Watch::new(pc.mark());
        (0..MANY).for_each(|n| watch.loaded(n.into(), Duration::from_millis(100)));
        assert!(pc.starts());
        assert!(!pc.at.join("pc").join("stale-a.bin").exists() && pc.at.join("pc").join("repaired-a.bin").exists());
        pc.prepares(0);
        assert!(!pc.starts());
        std::fs::remove_dir_all(pc.at).unwrap();
    }

    #[test]
    fn a_failed_final_flush_cannot_mark_the_preparation_complete() {
        let at = folder("finished-failed");
        std::fs::create_dir_all(&at).unwrap();
        let place = Place { name: "test".into(), made: 99, bytes: 0 };
        let cache = Finished::open_with(&at, &[9; HEAD], &place, true).unwrap();
        let read_only = File::open(at.join("finished-test.bin")).unwrap();
        cache.known.write(|(file, _)| *file = BufWriter::with_capacity(BUFFER, read_only));
        cache.add(7);
        assert!(!cache.flush());
        drop(cache);
        assert!(!Finished::open_with(&at, &[9; HEAD], &place, true).unwrap().has(7));
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn what_is_finished_is_known_the_next_time_for_the_same_driver_and_place() {
        let at = folder("finished");
        std::fs::create_dir_all(&at).unwrap();
        let place = |name: &str, made| Place { name: name.into(), made, bytes: 0 };
        let open = |head: u8, place: &Place| Finished::open(&at, &[head; HEAD], place).unwrap();
        let here = place("5b2c", 100);
        let first = open(1, &here);
        assert!(!first.has(7));
        [7, 8, 7, u128::MAX].into_iter().for_each(|name| first.add(name));
        assert!(first.has(7) && first.has(u128::MAX) && !first.has(9));
        drop(first);
        let file = at.join("finished-5b2c.bin");
        let len = || std::fs::metadata(&file).unwrap().len();
        assert_eq!(len() as usize, 8 + HEAD + 8 + 3 * EACH, "each once");
        // Another program's are its own.
        assert!(!open(1, &place("77", 100)).has(7));
        // Killed while it wrote the last one.
        OpenOptions::new().write(true).open(&file).unwrap().set_len(len() - 1).unwrap();
        let again = open(1, &here);
        assert!(again.has(7) && again.has(8) && !again.has(u128::MAX));
        again.add(9);
        drop(again);
        let again = open(1, &here);
        assert!(again.has(8) && again.has(9));
        drop(again);
        // Another driver, or the folder was emptied: nothing is.
        assert!(!open(2, &here).has(7));
        open(2, &here).add(7);
        assert!(open(2, &here).has(7) && !open(2, &place("5b2c", 101)).has(7));
        let _ = std::fs::remove_dir_all(&at);
    }
}
