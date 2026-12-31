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
//! and only what is gone is made. Once for each of Windows' files: if that does not help, it is not done at every start.
//! `LARP_PC_STALE_CACHE_REPAIR=0` does without.
//!
//! AMD's driver has the finished code in files of its own, and what [`super::compiled`] keeps is next to nothing without them. When they are emptied (as
//! its settings offer), Windows' file stays the one it was, and what a session draws with would be compiled whole while somebody plays, until enough of
//! it was slow. So a start on such a card looks at when those files were made ([`super::driver::Amds`]): if none is as old as the last name written down
//! here, or none is left of those an earlier start saw ([`judge`]), the names are gone through again before play. Anything less sure changes nothing.
//! `LARP_PC_DRIVER_EPOCH=0` does without that. (After `driver_held.rs` of EngineHook, GPL-3.0-or-later.)
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::hash::BuildHasherDefault;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, SystemTime};

use super::compiled::{HEAD, Name};
use super::driver::{Amds, Place};
use super::fast::Sum;
use super::prepare::Access;

/// (What the first kind named was not always there: [`super::driver::without_its_own`].)
const TAG: &[u8; 8] = b"HPCDONE2";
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

/// So many times in a row the names are gone through again because AMD's files are others. A driver that makes them anew at every start would have it done
/// before every play.
const IN_A_ROW: u8 = 2;

/// What is known of one of Windows' files beside the names: that it lost some of them, or that they were all gone through again because of that. Both
/// are for this card, driver and file only, as the names are.
pub(super) struct Mark {
    finished: PathBuf,
    stale: PathBuf,
    repaired: PathBuf,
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
            says: [&b"HPCSTAL1"[..], head, &place.made.to_le_bytes()].concat(),
            seen: file("driver"),
            amds: Amds::here(),
        }
    }

    fn stands(&self, file: &Path) -> bool {
        std::fs::read(file).is_ok_and(|have| have == self.says)
    }

    /// The names are to be gone through again.
    pub(super) fn is_stale(&self) -> bool {
        self.stands(&self.stale) || self.lost().is_some()
    }

    /// When the last name was written down, if they are of this card, driver and file.
    fn marked(&self) -> Option<SystemTime> {
        let mut file = File::open(&self.finished).ok()?;
        let mut begins = vec![0; self.says.len()];
        file.read_exact(&mut begins).ok()?;
        let ours = begins.strip_prefix(TAG).is_some_and(|of| of == &self.says[TAG.len()..]);
        file.metadata().and_then(|m| m.modified()).ok().filter(|_| ours)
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
        let (told, lost) = (self.stands(&self.stale), self.lost());
        if !told && lost.is_none() {
            return false;
        }
        // (First that it was done: whatever fails behind this, no start does it again and again.)
        let noted = lost.map_or(Ok(()), |times| self.note(times));
        let renamed = noted.and_then(|()| if told { std::fs::rename(&self.stale, &self.repaired) } else { Ok(()) });
        let done = renamed.and_then(|()| match std::fs::remove_file(&self.finished) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        });
        match &done {
            Ok(()) => tracing::info!("PC renderer: the driver shader cache had dropped precompiled entries: every pipeline is looked up there once more, and only what is missing is rebuilt"),
            Err(why) => tracing::warn!(%why, "PC renderer: the record of finished pipelines could not be reset, the driver shader cache is not repaired"),
        }
        done.is_ok()
    }
}

/// Counts, while the game runs, what was to be finished and was not.
struct Watch {
    mark: Mark,
    slow: AtomicU32,
}

impl Watch {
    fn new(mark: Mark) -> Watch {
        Watch { mark, slow: AtomicU32::new(0) }
    }

    /// A draw waited for a pipeline from disk, and its thread was at work for `work`.
    fn loaded(&self, work: Duration) {
        if work < SLOW || self.slow.fetch_add(1, Relaxed) + 1 != MANY {
            return;
        }
        let what = format!("{MANY} pipelines recorded as finished each took the driver {} ms or more to rebuild: the driver shader cache dropped precompiled entries", SLOW.as_millis());
        if self.mark.stands(&self.mark.repaired) {
            tracing::warn!("PC renderer: {what}, although it was repaired before. It is not repaired again by itself");
        } else if let Err(why) = std::fs::write(&self.mark.stale, &self.mark.says) {
            tracing::warn!(%why, "PC renderer: {what}, and that could not be written down for the next start");
        } else {
            tracing::warn!("PC renderer: {what}. The next start checks them all and rebuilds only what is missing (LARP_PC_STALE_CACHE_REPAIR=0: not)");
        }
    }
}

static WATCH: OnceLock<Watch> = OnceLock::new();

/// Nothing is missing by what is written down, so what is slow from now on was lost.
pub(super) fn watch(mark: Mark) {
    if repairs() {
        mark.sees();
        let _ = WATCH.set(Watch::new(mark));
    }
}

/// See [`Watch::loaded`].
pub(super) fn loaded(work: Duration) {
    if let Some(watch) = WATCH.get() {
        watch.loaded(work);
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
        (0..100_000).for_each(|_| watch.loaded(Duration::from_millis(2)));
        (0..1000).for_each(|_| watch.loaded(Duration::from_micros(49_999)));
        (1..MANY).for_each(|_| watch.loaded(Duration::from_millis(900)));
        assert!(!mark().is_stale() && !mark().settle());
        let names = Finished::open(&at, &[1; HEAD], &place).unwrap();
        assert!((0..100).all(|n| names.has(n)));
        drop(names);
        assert_eq!(std::fs::read_dir(&at).unwrap().count(), 1, "nothing else was written");
        std::fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn what_windows_lost_is_looked_for_once() {
        let at = stale_folder("finished-stale");
        let place = |name: &str, made| Place { name: name.into(), made, bytes: 0 };
        let (here, other) = (place("a", 5), place("b", 5));
        let mark = |place: &Place| Mark::new(&at, &[1; HEAD], place);
        let open = |place: &Place| Finished::open(&at, &[1; HEAD], place).unwrap();
        let slow = |place: &Place| {
            let watch = Watch::new(mark(place));
            (0..40).for_each(|_| watch.loaded(Duration::from_millis(100)));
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
        // It did not help: that is said, and not done at every start.
        slow(&here);
        assert!(!mark(&here).is_stale());
        // Windows has another file: that one may be repaired once, too.
        slow(&place("a", 6));
        assert!(mark(&place("a", 6)).settle());
        std::fs::remove_dir_all(at).unwrap();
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
        (0..MANY).for_each(|_| watch.loaded(Duration::from_millis(100)));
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
