//! The journal that is being written: what is wanted, the thread that writes it, and its end.
use std::fs::File;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::thread::Thread;
use std::time::{Duration, Instant};

use crate::file::{Head, Writer};
use crate::kinds::{KINDS, Kind};
use crate::store::Store;
use crate::{Every, Options, summary};

/// The level of each area, four bits each. Nought: nobody writes anything.
static WANTED: AtomicU64 = AtomicU64::new(0);
static RUNNING: OnceLock<Running> = OnceLock::new();

/// How long records wait at the most until they are in the file: what a crash may cost.
const WAIT: Duration = Duration::from_millis(250);

struct Running {
    store: Store,
    began: Instant,
    frame: AtomicU64,
    /// Every so many frames what stands at the moment is written; nought: by the clock.
    each: u32,
    since: AtomicU32,
    due: AtomicBool,
    facts: Mutex<Vec<(u64, String, String)>>,
    /// Time spent in the game's own threads, but for what [`note!`](crate::note) takes, and the longest at once.
    in_frames: [AtomicU64; 2],
    closing: AtomicBool,
    closed: (Mutex<bool>, Condvar),
    thread: OnceLock<Thread>,
}

/// What a journal begins with.
pub struct Start {
    pub options: Options,
    /// The folder it goes to, which is made if there is none.
    pub folder: PathBuf,
    /// Milliseconds since 1970, and how many minutes local time is ahead of that clock.
    pub began: u64,
    pub ahead: i64,
    /// What runs, on what, and how it is set.
    pub facts: Vec<(String, String)>,
    /// What the numbers of a unit stand for.
    pub lists: Vec<(String, Vec<String>)>,
    /// Notes how everything stands, as often as was asked for. On the journal's own thread.
    pub sample: Box<dyn FnMut() + Send>,
}

fn wanted(options: &Options) -> u64 {
    options.areas.iter().fold(0, |all, &area| all | u64::from(options.level.min(15)) << (4 * area as u32))
}

/// Whether this kind is written.
#[inline(always)]
pub fn wants<K: Kind>() -> bool {
    WANTED.load(Relaxed) >> (4 * K::AREA as u32) & 15 >= K::LEVEL as u64
}

/// Whether anything is.
#[inline(always)]
pub fn is_on() -> bool {
    WANTED.load(Relaxed) != 0
}

/// Whether there is a journal or was one in this session.
#[inline(always)]
pub fn was_on() -> bool {
    RUNNING.get().is_some()
}

/// Writes a record down, whether it is wanted or not: [`note!`](crate::note) asks first.
pub fn put<K: Kind>(record: &K) {
    if let Some(r) = RUNNING.get() {
        r.store.put(r.now(), r.frame.load(Relaxed), record);
    }
}

/// Nanoseconds since the journal began, as its records count them. None: there is none.
pub fn since_it_began() -> Option<u64> {
    RUNNING.get().map(Running::now)
}

/// Something in words that changed. (Rare: it takes a lock.)
pub fn fact(what: &str, said: &str) {
    if let Some(r) = RUNNING.get().filter(|_| is_on()) {
        lock(&r.facts).push((r.now(), what.to_owned(), without_names(said)));
    }
}

/// The engine's frame with this number ends. `began`: when whoever calls this began with what it does for the journal in this frame.
pub fn frame(number: u64, began: Instant) {
    let Some(r) = RUNNING.get() else { return };
    r.frame.store(number, Relaxed);
    if r.each != 0 && r.since.fetch_add(1, Relaxed) + 1 >= r.each {
        r.since.store(0, Relaxed);
        r.due.store(true, Release);
        r.wake();
    }
    let took = began.elapsed().as_nanos() as u64;
    r.in_frames[0].fetch_add(took, Relaxed);
    r.in_frames[1].fetch_max(took, Relaxed);
}

/// The game ends: what is there is written, with its summary. Waits so long for that at the most.
pub fn ends(time: Duration) {
    let Some(r) = RUNNING.get() else { return };
    r.closing.store(true, Release);
    r.wake();
    drop(r.closed.1.wait_timeout_while(lock(&r.closed.0), time, |closed| !*closed));
}

/// Begins a journal, and says where. One in a program's life.
pub fn start(start: Start) -> Result<PathBuf, String> {
    let Start { options, folder, began, ahead, facts, lists, sample } = start;
    let folder_said = |e: std::io::Error| format!("the journal's folder: {e}");
    std::fs::create_dir_all(&folder).map_err(folder_said)?;
    let path = folder.join(format!("journal-{}.tqj", summary::stamp(began, ahead)));
    let every = match options.every {
        Every::Frames(1) => "every frame".into(),
        Every::Frames(n) => format!("every {n} frames"),
        Every::Time(time) => format!("every {} s", time.as_secs()),
    };
    let facts = facts.into_iter().map(|(what, said)| (what, without_names(&said))).collect();
    let head = Head { began, ahead, level: options.level, every, areas: Head::areas_of(options.level, &options.areas), facts, lists };
    let file = File::create_new(&path).map_err(|e| format!("the journal's file: {e}"))?;
    let writer = Writer::new(file, &head, KINDS).map_err(|e| format!("the journal's file: {e}"))?;
    let running = Running {
        store: Store::new(options.room),
        began: Instant::now(),
        frame: AtomicU64::new(0),
        each: if let Every::Frames(n) = options.every { n } else { 0 },
        since: AtomicU32::new(0),
        due: AtomicBool::new(false),
        facts: Mutex::default(),
        in_frames: Default::default(),
        closing: AtomicBool::new(false),
        closed: Default::default(),
        thread: OnceLock::new(),
    };
    RUNNING.set(running).map_err(|_| "there is a journal already")?;
    let (own, wants) = (path.clone(), wanted(&options));
    let work = move || {
        let r = RUNNING.get().expect("it was set above");
        let _ = r.thread.set(std::thread::current());
        summaries_that_are_missing(&folder, &own);
        r.write(writer, &options, sample);
        // (The file is closed by now.)
        if let Err(why) = summary::beside(&own) {
            eprintln!("journal: no summary: {why}");
        }
        *lock(&r.closed.0) = true;
        r.closed.1.notify_all();
    };
    // (Before the thread is there: its first look is the first sample.)
    WANTED.store(wants, Release);
    std::thread::Builder::new().name("pc-journal".into()).spawn(work).map_err(|e| {
        WANTED.store(0, Release);
        format!("the journal's thread: {e}")
    })?;
    Ok(path)
}

impl Running {
    fn now(&self) -> u64 {
        self.began.elapsed().as_nanos() as u64
    }

    fn wake(&self) {
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }

    /// Until the game ends, or the file is as large as it may get, or cannot be written any more.
    fn write(&self, mut writer: Writer<File>, options: &Options, mut sample: Box<dyn FnMut() + Send>) {
        let every = if let Every::Time(time) = options.every { Some(time) } else { None };
        let (mut next, mut worked) = (Instant::now(), Duration::ZERO);
        let (mut full, mut broken) = (false, false);
        loop {
            let began = Instant::now();
            let last = self.closing.load(Acquire);
            let by_clock = every.filter(|_| began >= next).map(|time| next = (next + time).max(began)).is_some();
            if (self.due.swap(false, Acquire) || by_clock || last) && is_on() {
                // (A mistake in what is measured ends the measuring, not the journal.)
                if !broken && catch_unwind(AssertUnwindSafe(&mut sample)).is_err() {
                    broken = true;
                    fact("stopped", "what stands at a moment is not measured any more: a panic in that");
                }
                crate::note!(Itself {
                    written: writer.records,
                    dropped: self.store.dropped(),
                    bytes: writer.bytes,
                    thread: worked.as_nanos() as u64,
                    in_frames: self.in_frames[0].load(Relaxed),
                    longest_in_a_frame: self.in_frames[1].load(Relaxed),
                    memory: self.store.bytes(),
                });
            }
            if last {
                WANTED.store(0, Release);
            }
            if let Err(why) = self.pass_on(&mut writer, last) {
                eprintln!("journal: it cannot be written any more: {why}");
                WANTED.store(0, Release);
                return;
            }
            if !full && writer.bytes >= options.most_bytes {
                full = true;
                WANTED.store(0, Release);
                let _ = writer.fact(self.now(), "stopped", &format!("the file has reached its limit of {} MiB", options.most_bytes >> 20));
            }
            if last {
                let _ = writer.end(self.now(), self.store.dropped());
                return;
            }
            worked += began.elapsed();
            if !self.store.is_filling() {
                std::thread::park_timeout(every.map_or(WAIT, |_| WAIT.min(next.saturating_duration_since(Instant::now()))));
            }
        }
    }

    fn pass_on(&self, writer: &mut Writer<File>, last: bool) -> std::io::Result<()> {
        for (time, what, said) in std::mem::take(&mut *lock(&self.facts)) {
            writer.fact(time, &what, &said)?;
        }
        self.store.empty(last, |raw| writer.record(raw));
        writer.flush()
    }
}

/// Journals of before that nobody could close (the PC went off, the game was killed) get their summary now.
fn summaries_that_are_missing(folder: &Path, own: &Path) {
    /// More than this is not read while somebody waits for the game.
    const MOST: u64 = 64 << 20;
    let Ok(all) = std::fs::read_dir(folder) else { return };
    for path in all.flatten().map(|entry| entry.path()) {
        let missing = path.extension().is_some_and(|e| e == "tqj") && path != own && !path.with_extension("txt").exists();
        if missing && path.metadata().is_ok_and(|m| m.len() <= MOST) {
            let _ = summary::beside(&path);
        }
    }
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A text that may leave this PC: no folders and no name of who sits at it.
fn without_names(text: &str) -> String {
    let user = ["USERNAME", "USER"].iter().find_map(|name| std::env::var(name).ok()).filter(|user| user.chars().count() >= 3);
    unnamed(text, user.as_deref())
}

fn unnamed(text: &str, user: Option<&str>) -> String {
    let is_path = |word: &str| word.contains('\\') || word.contains(":/") || word.matches('/').count() >= 2;
    // (A path may have blanks in it: from its beginning to the end of its part of the text nothing stays.)
    let part = |part: &str| match part.split(' ').position(is_path) {
        Some(at) => {
            let before: Vec<_> = part.split(' ').take(at).collect();
            let name = part.split(' ').nth(at).and_then(|word| word.split_once('=')).filter(|(name, _)| !is_path(name));
            [before.join(" "), name.map_or(String::new(), |(name, _)| format!("{name}=")) + "(a path)"].join(if at == 0 { "" } else { " " })
        }
        None => part.to_owned(),
    };
    let text = text.split(", ").map(part).collect::<Vec<_>>().join(", ");
    match user {
        Some(user) => text.split(' ').map(|word| if word.to_lowercase().contains(&user.to_lowercase()) { "(a name)" } else { word }).collect::<Vec<_>>().join(" "),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Area;

    #[test]
    fn a_text_that_leaves_the_pc_has_no_folders_and_no_names() {
        let says = |text| unnamed(text, Some("Vincent"));
        assert_eq!(says("resolution=2560x1440, frame_rate=60"), "resolution=2560x1440, frame_rate=60");
        assert_eq!(says(r"a=1, file=D:\My Games\x y.ini, b=2"), "a=1, file=(a path), b=2");
        assert_eq!(says(r"D:\My Games\Vincent\settings.ini"), "(a path)");
        assert_eq!(says("read from /home/me/x, b=2"), "read from (a path), b=2");
        assert_eq!(says("the PC of vincent-pc is fast"), "the PC of (a name) is fast");
        assert_eq!(unnamed("NVIDIA GeForce RTX 3070 Ti, 32.0.16.2147", None), "NVIDIA GeForce RTX 3070 Ti, 32.0.16.2147");
    }

    #[test]
    fn an_area_is_written_from_its_level_on() {
        let of = |level, areas: &[Area]| wanted(&Options { level, areas: areas.to_vec(), ..Options::off() });
        assert_eq!(of(0, Area::ALL), 0);
        assert_eq!(of(3, &[Area::Always, Area::Vram]), 0x303);
        assert_eq!(of(1, Area::ALL), 0x1_1111_1111);
    }
}
