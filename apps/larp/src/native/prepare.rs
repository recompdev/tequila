//! The pipelines made before play: the game's program once more, told to compile everything it lacks and to end (`LARP_PC_RENDER_COMPILE`;
//! `native/docs/PC_RENDER.md`, "Pipelines before play"). It has to be that program at that path, for Windows keeps half of the work for the path alone.
//!
//! How far it is stands in a page of memory it shares with the process that started it ([`Sheet`]), here with `tequila native-prepare`, which prints
//! it for the window. Whoever ends that, ends the compiling: what is made is kept, and the next time goes on there.
//!
//! **Behind the game and not beside it**: the files of what is kept have one writer, so a game that runs beside the compiling would keep nothing. After
//! "Play now", and after a first session that had no list of pipelines yet (before that one only what needs no list is made), `tequila native-later` therefore waits until the game is closed, goes on at idle priority without a window, and gives way to the next
//! start ([`stop_later`]). From Darner's `native/prepare.rs` (GPL-3.0-or-later).

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};

use super::window::{PIPELINES, STEPS_DONE, step_line};

/// Says for which card, driver, runtime and programs everything was made.
const DONE: &str = "prepared.txt";
/// Held open by the process that makes the rest behind the game, and the file that asks it to stop.
const LOCK: &str = "preparing.lock";
const STOP: &str = "preparing.stop";
/// The pipelines this driver's compiler crashes on, in the cache: a line that says for which card and driver, and one for each.
const BROKEN: &str = "pipelines/pc/broken.txt";
/// The lists of the engine's pipelines in the cache: what the native program saw it create, and the classic version.
const LISTS: [&str; 2] = ["pipelines/pc/created.bin", "pipelines/created-pipelines.bin"];
/// What they grow by in a session that met something new here and there; the program itself sees to that much (some 600 bytes a pipeline).
pub(super) const LITTLE: u64 = 512 << 10;
/// What it takes on the cache's disk.
const ROOM: u64 = 3 << 30;
/// Ended normally, and something is still missing.
const NOT_ALL: i32 = 3;
/// The compiler ended itself, because the driver refuses every new pipeline for want of memory (`native/`'s `prepare.rs`), and what to do about it.
const REFUSES: u32 = 0x8007_000e;
const REFUSED: &str = "the graphics driver says it has no memory for them, but this PC has enough. Install the driver again (NVIDIA: tick \"Perform a \
     clean installation\"), then use Clear Shader Cache and Prepare Shaders once";
/// The same under Wine or Proton (issue 660): there, no driver of Windows is installed that could be installed again.
const REFUSED_WINE: &str = "the graphics driver says it has no memory for them, but this PC has enough. Under Wine or Proton that comes from \
     the translation to Vulkan or the Linux driver: try another Proton version or driver, then use Clear Shader Cache and Prepare Shaders once";

fn refused(wine: bool) -> &'static str {
    if wine { REFUSED_WINE } else { REFUSED }
}

/// How long the compiler has to end what it has begun; and until the first number comes, how long nothing may be heard (`native/`'s `prepare.rs`).
const PATIENCE: Duration = Duration::from_secs(12);
const SILENT: Duration = Duration::from_secs(120);
const LOOK: Duration = Duration::from_millis(200);

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const IDLE_PRIORITY_CLASS: u32 = 0x40;

/// Whether `LARP_STEADY_INDIRECT_LIGHT` asks for the pack's own indirect-light shader (`0` or `off`),
/// matching `tequila_pc::render::renewed::light_stays`.
fn steady_light_key() -> &'static str {
    let off = std::env::var("LARP_STEADY_INDIRECT_LIGHT")
        .is_ok_and(|v| {
            let s = v.trim();
            s == "0" || s.eq_ignore_ascii_case("off")
        });
    if off { "steady=0" } else { "steady=1" }
}

/// Whether `LARP_STEADY_LEAVES` asks for the steady light's build for leaves, as
/// `tequila_pc::render::renewed::leaves_asked` reads it.
fn steady_leaves_asked(said: Option<&str>) -> bool {
    said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// What the pipelines are made for.
fn name(card: &str, folder: &Path) -> String {
    name_with(card, folder, steady_leaves_asked(std::env::var("LARP_STEADY_LEAVES").ok().as_deref()))
}

/// [`name`]; `leaves`: with the build for leaves. Without it the name is what it was before there was one.
fn name_with(card: &str, folder: &Path, leaves: bool) -> String {
    let file = |name: &str| {
        let is = std::fs::metadata(folder.join(name)).ok();
        let time = is.as_ref().and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos());
        format!("{} {time}", is.map_or(0, |m| m.len()))
    };
    let mut of = [card, &folder.to_string_lossy(), &file("render.pack"), &file("render.pipelines"), &file("D3D12/D3D12Core.dll"), steady_light_key()].join("\n");
    if leaves {
        of.push_str("\nleaves=1");
    }
    blake3::hash(of.as_bytes()).to_hex().to_string()
}

/// One round of compiling.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Job {
    pub(super) program: PathBuf,
    /// 1: all of the processor's threads but two.
    pub(super) threads: usize,
    pub(super) log: Option<PathBuf>,
    /// The card and its driver ([`super::card`]).
    pub(super) card: String,
    pub(super) cache: PathBuf,
}

impl Job {
    fn folder(&self) -> &Path {
        self.program.parent().unwrap_or(Path::new("."))
    }

    /// `tequila <what>` with this job. The other half is [`Self::read`].
    pub(super) fn command(&self, what: &str) -> Result<Command> {
        let mut other = Command::new(std::env::current_exe()?);
        other.arg(what).arg(&self.program).arg(self.threads.to_string()).arg(self.log.as_deref().unwrap_or(Path::new("-"))).arg(&self.card).arg(&self.cache);
        Ok(other)
    }

    pub(super) fn read(given: &[PathBuf]) -> Result<Job> {
        let [program, threads, log, card, cache] = given else { bail!("not such a job: {given:?}") };
        Ok(Job {
            program: program.clone(),
            threads: threads.to_string_lossy().parse().context("the number of threads")?,
            log: (log != Path::new("-")).then(|| log.clone()),
            card: card.to_string_lossy().into_owned(),
            cache: cache.clone(),
        })
    }

    fn lists(&self) -> impl Iterator<Item = u64> {
        let all = [self.folder().join(super::making::LIST)].into_iter().chain(LISTS.map(|list| self.cache.join(list)));
        all.map(|list| std::fs::metadata(list).map_or(0, |m| m.len()))
    }

    /// Whether anybody knows what the engine creates. (A list begins with eight bytes that say what it is.)
    pub(super) fn has_list(&self) -> bool {
        self.lists().any(|bytes| bytes > 8)
    }

    /// (Somebody may have emptied the cache since. The game's program looks closer by itself.)
    pub(super) fn is_done(&self) -> bool {
        let note = std::fs::read_to_string(self.folder().join(DONE)).unwrap_or_default();
        let known = note.trim().split_once(' ').filter(|(of, _)| *of == name(&self.card, self.folder())).and_then(|(_, bytes)| bytes.parse::<u64>().ok());
        known.is_some_and(|bytes| self.lists().sum::<u64>() <= bytes + LITTLE)
            && std::fs::metadata(self.cache.join("pipelines/pc/pipelines.list")).is_ok_and(|list| list.len() > 0)
    }

    pub(super) fn no_room(&self) -> Option<String> {
        std::fs::create_dir_all(&self.cache).ok()?;
        super::room_for(&self.cache, ROOM, "them").err().map(|why| why.to_string())
    }

    /// `tequila native-prepare`. Without a list of pipelines it has done its work when what needs none is made (`native/`'s `prepare.rs`); that is not
    /// everything, so nothing is written down of it.
    pub(super) fn before_play(&self) -> Result<i32> {
        let (first, last) = (!self.has_list(), std::cell::Cell::new(Far::default()));
        let whole = self.compile(0, &|far| {
            last.set(far);
            let Far { missing, made, work, done, .. } = far;
            println!("{}", step_line(1, 1, PIPELINES, (done.into(), work.into()), (missing > 0).then_some((made.into(), missing.into()))));
            true
        })?;
        let over = whole || first && last.get().all_made();
        if over {
            println!("{STEPS_DONE}");
        }
        Ok(if over { 0 } else { NOT_ALL })
    }

    /// `tequila native-later`.
    pub(super) fn behind_the_game(&self) -> Result<i32> {
        // (Another one waits already.)
        let Some(_lock) = held(&self.folder().join(LOCK)) else { return Ok(0) };
        let stop = self.folder().join(STOP);
        let _ = std::fs::remove_file(&stop);
        // The game may start itself again: it is closed when nothing has run for a while.
        let mut closed = None::<Instant>;
        while closed.is_none_or(|since| since.elapsed() < Duration::from_secs(10)) {
            if stop.exists() {
                return Ok(0);
            }
            closed = if super::runs(&self.program) { None } else { closed.or_else(|| Some(Instant::now())) };
            std::thread::sleep(Duration::from_secs(1));
        }
        // (`LARP_GAME_DIR`: as the game's program was given it.)
        let game = PathBuf::from(std::env::var_os("LARP_GAME_DIR").unwrap_or_default()).join(super::GAME);
        super::make_list(self.folder(), &game, &super::list::lists_in(&self.cache.join("pipelines")));
        if !self.has_list() || self.no_room().is_some() {
            return Ok(NOT_ALL);
        }
        Ok(if self.compile(IDLE_PRIORITY_CLASS, &|_| !stop.exists())? { 0 } else { NOT_ALL })
    }

    /// Has everything compiled that is missing; whether nothing is, afterwards, which is written down then.
    fn compile(&self, priority: u32, look: &dyn Fn(Far) -> bool) -> Result<bool> {
        let mut other = Command::new(&self.program);
        other.current_dir(self.folder()).env("LARP_PC_RENDER_COMPILE", self.threads.to_string());
        match &self.log {
            Some(log) => other.env("LARP_LOG_FILE", log),
            None => other.env_remove("LARP_LOG_FILE"),
        };
        other.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW | priority);
        let of = format!("{} {}", name(&self.card, self.folder()), self.lists().sum::<u64>());
        let (crashes, came) = with_sheet(other, look);
        if crashes > 0 {
            for line in broken(&std::fs::read_to_string(self.cache.join(BROKEN)).unwrap_or_default()) {
                println!("{line}");
            }
        }
        let whole = came?;
        if whole {
            super::put(&self.folder().join(DONE), of.as_bytes())?;
        }
        Ok(whole)
    }
}

/// What there is to say of the list of pipelines the driver's compiler crashes on.
fn broken(list: &str) -> Vec<String> {
    const TOLD: usize = 40;
    let all: Vec<&str> = list.lines().skip(1).collect();
    if all.is_empty() {
        return vec!["native         no single pipeline was found that the driver's compiler crashes on".to_owned()];
    }
    let first = format!("native         {} pipelines are left out, because this driver's compiler crashes on them:", all.len());
    [first].into_iter().chain(all.iter().take(TOLD).map(|line| format!("native         left out: {line}"))).collect()
}

/// Without a window, and with a life of its own.
pub(super) fn alone(other: &mut Command) -> &mut Command {
    other.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).env_remove("LARP_LOG_FILE").creation_flags(CREATE_NO_WINDOW | IDLE_PRIORITY_CLASS)
}

/// The file, open for nobody else until it is dropped.
fn held(file: &Path) -> Option<File> {
    OpenOptions::new().write(true).create(true).truncate(false).share_mode(0).open(file).ok()
}

/// Has the process that works behind the last game stop, if there is one, and waits for it.
pub(super) fn stop_later(folder: &Path) {
    let (lock, stop) = (folder.join(LOCK), folder.join(STOP));
    if !lock.exists() || held(&lock).is_some() {
        return;
    }
    println!("native         pipelines are being made in the background: that stops now");
    if std::fs::write(&stop, b"").is_err() {
        return;
    }
    let began = Instant::now();
    while held(&lock).is_none() && began.elapsed() < PATIENCE + Duration::from_secs(5) {
        std::thread::sleep(LOOK);
    }
    let _ = std::fs::remove_file(&stop);
}

// ---- What the two processes tell each other ----------------------------------------------------------------------------------------------

/// How far it is: how many pipelines were looked at, how many are missing and made, and the same two by what they cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Far {
    looked: u32,
    missing: u32,
    made: u32,
    work: u32,
    done: u32,
    /// Work required before play and how many of those pipelines are still missing.
    early: u32,
    first: u32,
}

impl Far {
    /// It has looked, and all it found missing is done.
    fn all_made(self) -> bool {
        self.looked > 0 && self.made == self.missing
    }
}

/// The page as `native/`'s `render/prepare.rs` has it: both have to be the same.
#[repr(C)]
struct Sheet {
    /// [`Far`], in its order.
    far: [AtomicU32; 7],
    stop: AtomicU32,
    whole: AtomicU32,
    /// The names of the driver's files, which the game's program asks for itself.
    len: AtomicU32,
    text: [AtomicU8; 16 << 10],
    /// So many pipelines were found that the driver's compiler crashes on, by all processes that had this page.
    listed: AtomicU32,
    /// What each thread compiles, for the next process when this one crashes: only they read it.
    _hand: [AtomicU64; 1920],
}
/// (`native/` has the same number.)
const _: () = assert!(size_of::<Sheet>() == 31_792);

/// Where the program looks for the page's handle and that of the process that started it.
const SHARED: &str = "TEQUILA_SHARED";

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        unsafe { CloseHandle(self.0) };
    }
}

struct Shared {
    memory: Handle,
    at: *const Sheet,
}

impl Shared {
    fn new() -> Result<Shared> {
        let inherited = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 1 };
        // SAFETY: a plain creation: memory without a file or a name, all noughts.
        let memory = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, &inherited, PAGE_READWRITE, 0, size_of::<Sheet>() as u32, std::ptr::null()) };
        if memory.is_null() {
            return Err(std::io::Error::last_os_error()).context("memory for two processes");
        }
        let memory = Handle(memory);
        // SAFETY: a view of all of it.
        let at = unsafe { MapViewOfFile(memory.0, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, size_of::<Sheet>()) }.Value;
        if at.is_null() {
            return Err(std::io::Error::last_os_error()).context("memory for two processes");
        }
        Ok(Shared { memory, at: at.cast() })
    }

    fn sheet(&self) -> &Sheet {
        // SAFETY: a view as large as a sheet, there as long as this; it is all atomics, for which any bytes will do.
        unsafe { &*self.at }
    }

    fn far(&self) -> Far {
        let [looked, missing, made, work, done, early, first] = std::array::from_fn(|i| self.sheet().far[i].load(Ordering::Acquire));
        Far { looked, missing, made, work, done, early, first }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the view made in `new`, once.
        unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at.cast_mut().cast() }) };
    }
}

/// The processes that compile, one after another: when one crashes, the next goes on, and how far they are counts for all of them together.
#[derive(Default)]
struct Runs {
    crashes: u32,
    /// So many of them one after another that made nothing and found nothing out.
    idle: u32,
    listed: u32,
    /// What those that crashed had made, and the same by what it costs.
    made: u32,
    done: u32,
    /// Of that, what comes before everything else.
    early: u32,
    shown: Far,
}

impl Runs {
    /// With more crashes than this it is the driver or the PC, and not some pipelines.
    const MOST: u32 = 30;
    const IDLE: u32 = 3;

    /// How far all of them are, when this one is so far. `over`: it has ended, and not because somebody wanted that.
    fn far(&mut self, now: Far, over: bool) -> Far {
        let Far { looked, missing, made, work, done, early, first } = now;
        // (While another one looks for what is missing, it stays as it was.)
        if self.crashes == 0 || missing > 0 || over && looked > 0 {
            self.shown = Far {
                looked,
                missing: self.made + missing,
                made: self.made + made,
                work: self.done + work,
                done: self.done + done,
                early: self.early + early,
                first,
            };
        }
        self.shown
    }

    /// One crashed that was so far; `listed` pipelines were found to be the cause by now. Whether to start another.
    fn again(&mut self, now: Far, listed: u32) -> bool {
        self.crashes += 1;
        self.idle = if now.made > 0 || listed > self.listed { 0 } else { self.idle + 1 };
        (self.listed, self.made, self.done) = (listed, self.made + now.made, self.done + now.done);
        self.early += now.done.min(now.early);
        self.crashes < Self::MOST && self.idle < Self::IDLE
    }
}

/// Whether a process that ended so crashed: Windows ended it for an error (0xc...). One that was ended from outside, or ended itself, has another code;
/// a console that was closed and a session that ends have these three.
fn crashed(ended: ExitStatus) -> bool {
    const FROM_OUTSIDE: [u32; 3] = [0xc000_013a, 0xc000_0142, 0xc000_026b];
    ended.code().is_some_and(|code| code as u32 >> 30 == 3 && !FROM_OUTSIDE.contains(&(code as u32)))
}

/// Runs the process that compiles to its end, and another one when it crashes ([`Runs`]). `look` hears what is new and says whether to go on (it is asked
/// again and again). How often it crashed, and whether nothing is missing then.
fn with_sheet(other: Command, look: &dyn Fn(Far) -> bool) -> (u32, Result<bool>) {
    let mut runs = Runs::default();
    let came = run(other, look, &mut runs);
    (runs.crashes, came)
}

fn run(mut other: Command, look: &dyn Fn(Far) -> bool, runs: &mut Runs) -> Result<bool> {
    let shared = Shared::new()?;
    // SAFETY: a handle of this process that says no more than whether it still runs; one started from here on can have it.
    let own = Handle(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 1, std::process::id()) });
    if own.0.is_null() {
        return Err(std::io::Error::last_os_error()).context("a handle of this process");
    }
    other.env(SHARED, format!("{},{}", shared.memory.0 as usize, own.0 as usize));
    let mut start = move || other.spawn().context("starting the program that makes the pipelines");
    let mut other = start()?;
    let (mut last, mut heard, mut stopped, mut hung) = (None, Instant::now(), None::<Instant>, false);
    let ended = loop {
        if let Some(ended) = other.try_wait()? {
            if stopped.is_some() || hung || !crashed(ended) {
                break ended;
            }
            let far = shared.far();
            if !runs.again(far, shared.sheet().listed.load(Ordering::Acquire)) {
                look(runs.shown);
                bail!("the program that makes the pipelines crashed {} times, now with {ended}; it is not started again", runs.crashes);
            }
            println!("native         the program that makes the pipelines crashed ({ended}) when it had made {} of {}; it goes on", far.made, far.missing);
            shared.sheet().far.iter().for_each(|n| n.store(0, Ordering::Release));
            (last, heard) = (None, Instant::now());
            other = start()?;
        }
        let far = shared.far();
        if last != Some(far) {
            (last, heard) = (Some(far), Instant::now());
        }
        if !look(runs.far(far, false)) && stopped.is_none() {
            shared.sheet().stop.store(1, Ordering::Release);
            stopped = Some(Instant::now());
        }
        hung |= far.missing == 0 && heard.elapsed() > SILENT;
        if hung || stopped.is_some_and(|since| since.elapsed() > PATIENCE) {
            let _ = other.kill();
        }
        std::thread::sleep(LOOK);
    };
    look(runs.far(shared.far(), stopped.is_none()));
    if hung {
        bail!("nothing was heard of the program that makes the pipelines for {} s", SILENT.as_secs());
    }
    if !ended.success() && stopped.is_none() {
        if ended.code() == Some(REFUSES as i32) {
            bail!(refused(super::card::on_wine()));
        }
        bail!("the program that makes the pipelines ended with {ended}");
    }
    Ok(shared.sheet().whole.load(Ordering::Acquire) != 0)
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;
    use std::cell::RefCell;

    fn job(at: &Path) -> Job {
        Job { program: at.join("native/tequila.exe"), threads: 9, log: None, card: "card one".into(), cache: at.join("cache") }
    }

    #[test]
    fn the_shared_page_matches_the_native_compiler() {
        use std::mem::offset_of;

        assert_eq!(offset_of!(Sheet, far), 0);
        assert_eq!(offset_of!(Sheet, stop), 28);
        assert_eq!(offset_of!(Sheet, whole), 32);
        assert_eq!(offset_of!(Sheet, len), 36);
        assert_eq!(offset_of!(Sheet, text), 40);
        assert_eq!(offset_of!(Sheet, listed), 40 + (16 << 10));
        assert_eq!(offset_of!(Sheet, _hand), 48 + (16 << 10));
    }

    #[test]
    fn a_job_comes_through_the_command_line() {
        for log in [None, Some(PathBuf::from("C:/logs/a b.log"))] {
            let job = Job { log, ..job(Path::new("C:/games")) };
            let given: Vec<_> = job.command("native-later").unwrap().get_args().skip(1).map(PathBuf::from).collect();
            assert_eq!(Job::read(&given).unwrap(), job);
        }
        assert!(Job::read(&[]).is_err());
    }

    #[test]
    fn done_is_for_this_card_and_these_files_and_an_empty_cache_is_not() {
        let at = Scratch::new("done");
        let (job, folder) = (job(&at.0), at.0.join("native"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(at.0.join("cache/pipelines/pc")).unwrap();
        assert!(!job.has_list());
        std::fs::write(at.0.join("cache").join(LISTS[0]), b"VICPSOS1").unwrap();
        assert!(!job.has_list());
        std::fs::write(at.0.join("cache").join(LISTS[0]), b"VICPSOS1 and more").unwrap();
        assert!(job.has_list());
        std::fs::write(folder.join(DONE), format!("{} 17", name("card one", &folder))).unwrap();
        assert!(!job.is_done());
        std::fs::write(at.0.join("cache/pipelines/pc/pipelines.list"), b"x").unwrap();
        assert!(job.is_done());
        // A session that met a few more changes nothing; the first one, which met them all, does.
        std::fs::write(at.0.join("cache").join(LISTS[0]), vec![0; 100 << 10]).unwrap();
        assert!(job.is_done());
        std::fs::write(at.0.join("cache").join(LISTS[0]), vec![0; 1 << 20]).unwrap();
        assert!(!job.is_done());
        std::fs::write(at.0.join("cache").join(LISTS[0]), b"VICPSOS1 and more").unwrap();
        assert!(!Job { card: "card two".into(), ..job }.is_done());
        let before = name("card", &folder);
        assert_eq!(before, name("card", &folder));
        assert_ne!(before, name("card, driver 2", &folder));
        std::fs::write(folder.join("render.pack"), b"x").unwrap();
        assert_ne!(before, name("card", &folder));
    }

    #[test]
    fn steadier_leaves_are_part_of_what_the_pipelines_are_made_for() {
        assert!(!steady_leaves_asked(None));
        assert!(!["", "0", "off", "false", "2"].iter().any(|said| steady_leaves_asked(Some(said))));
        assert!(["1", " On ", "true", "yes"].iter().all(|said| steady_leaves_asked(Some(said))));
        let at = Scratch::new("leaves");
        let [off, on] = [false, true].map(|leaves| name_with("card", &at.0, leaves));
        assert_ne!(off, on);
        // Nobody who did not ask for them prepares anew.
        let file = |name: &str| {
            let is = std::fs::metadata(at.0.join(name)).ok();
            format!("{} 0", is.map_or(0, |m| m.len()))
        };
        let before = ["card", &at.0.to_string_lossy(), &file("render.pack"), &file("render.pipelines"), &file("D3D12/D3D12Core.dll"), steady_light_key()].join("\n");
        assert_eq!(off, blake3::hash(before.as_bytes()).to_hex().to_string());
    }

    /// The other process of the test below: this test program once more, which does what the game's does with the page.
    #[test]
    fn stands_in_for_the_program_that_compiles() {
        let Ok(how) = std::env::var("TEQUILA_TEST_COMPILES") else { return };
        let handle = std::env::var(SHARED).unwrap().split_once(',').unwrap().0.parse::<usize>().unwrap();
        // SAFETY: the handle this process inherited, and a view of all of it.
        let sheet = unsafe { &*MapViewOfFile(handle as HANDLE, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, size_of::<Sheet>()).Value.cast::<Sheet>() };
        for made in 0..=4 {
            [100, 4, made, 40, made * 10, 20, 2u32.saturating_sub(made)].iter().zip(&sheet.far).for_each(|(n, to)| to.store(*n, Ordering::Release));
            std::thread::sleep(Duration::from_millis(500));
            if sheet.stop.load(Ordering::Acquire) != 0 {
                return;
            }
        }
        assert_ne!(how, "fails");
        if how == "is refused" {
            std::process::exit(REFUSES as i32);
        }
        if let Some(marks) = how.strip_prefix("crashes ") {
            // So many times, and each finds one pipeline out.
            let (times, folder) = marks.split_once(' ').unwrap();
            let before = std::fs::read_dir(folder).unwrap().count();
            if before < times.parse().unwrap() {
                std::fs::write(Path::new(folder).join(before.to_string()), b"").unwrap();
                sheet.listed.fetch_add(1, Ordering::Release);
                std::process::exit(0xc000_0005_u32 as i32);
            }
        }
        sheet.whole.store(1, Ordering::Release);
    }

    #[test]
    fn a_start_without_a_list_is_through_when_all_it_found_is_made() {
        let far = |looked, missing, made| Far { looked, missing, made, ..Far::default() };
        assert!(far(9, 9, 9).all_made() && far(9, 0, 0).all_made());
        // Broken off, or ended before it had looked.
        assert!(!far(9, 9, 8).all_made() && !far(0, 0, 0).all_made());
    }

    #[test]
    fn the_other_process_says_how_far_it_is_and_stops_when_asked() {
        let other = |how: &str| {
            let mut other = Command::new(std::env::current_exe().unwrap());
            other.args(["--exact", "native::prepare::tests::stands_in_for_the_program_that_compiles"]).env("TEQUILA_TEST_COMPILES", how);
            other.stdout(Stdio::null()).stderr(Stdio::null());
            other
        };
        let heard = RefCell::new(Vec::new());
        assert!(with_sheet(other("all"), &|far| (heard.borrow_mut().push(far), true).1).1.unwrap());
        assert_eq!(heard.borrow().last(), Some(&Far { looked: 100, missing: 4, made: 4, work: 40, done: 40, early: 20, first: 0 }));
        assert!(heard.borrow().iter().any(|far| far.made == 1 && far.first == 1));
        assert!(!with_sheet(other("all"), &|far| far.made < 1).1.unwrap());
        let (crashes, came) = with_sheet(other("fails"), &|_| true);
        assert!(crashes == 0 && came.is_err());
        // A driver that refuses them all: nobody starts another, and the player hears what to do.
        let (crashes, came) = with_sheet(other("is refused"), &|_| true);
        assert_eq!((crashes, came.unwrap_err().to_string().as_str()), (0, REFUSED));
        assert!(refused(false) == REFUSED && refused(true).contains("Proton") && !refused(true).contains("NVIDIA"));
        // One that crashes is started again, and all of them count together; not when it was to stop.
        let at = Scratch::new("crashes");
        std::fs::create_dir_all(&at.0).unwrap();
        let how = format!("crashes 2 {}", at.0.display());
        heard.borrow_mut().clear();
        let (crashes, came) = with_sheet(other(&how), &|far| (heard.borrow_mut().push(far), true).1);
        assert_eq!((crashes, came.unwrap()), (2, true));
        assert_eq!(heard.borrow().last(), Some(&Far { looked: 100, missing: 12, made: 12, work: 120, done: 120, early: 60, first: 0 }));
        assert!(heard.borrow().is_sorted_by_key(|far| far.done), "it never goes back");
    }

    #[test]
    fn crashes_are_told_from_other_ends_and_have_a_limit() {
        use std::os::windows::process::ExitStatusExt;
        let ended = |code: u32| crashed(ExitStatus::from_raw(code));
        assert!([0xc000_0005, 0xc000_0409, 0xc000_00fd].into_iter().all(ended));
        // By us or the player, a console that was closed, the end of the session, an error of its own.
        assert!(![0, 1, 101, 0x4001_0004, 0xc000_013a, 0xc000_026b, REFUSES].into_iter().any(ended));
        let made = |made| Far { looked: 9, missing: 9, made, ..Far::default() };
        // Nothing comes of it: a few times.
        let mut runs = Runs::default();
        assert_eq!([made(5), made(0), made(0), made(0)].map(|far| runs.again(far, 0)), [true, true, true, false]);
        // One pipeline after another is found, or something is made each time: longer, but not for ever.
        let mut runs = Runs::default();
        assert_eq!((1..100).take_while(|n| runs.again(made(0), n / 2)).count(), 29);
        let mut runs = Runs::default();
        assert_eq!((1..100).take_while(|_| runs.again(made(1), 0)).count(), 29);
    }

    #[test]
    fn the_pipelines_a_driver_crashes_on_are_named() {
        assert_eq!(broken("for a card\n05 compute 07\n"), [
            "native         1 pipelines are left out, because this driver's compiler crashes on them:",
            "native         left out: 05 compute 07",
        ]);
        assert!(broken("").len() == 1 && broken(&"x\n".repeat(100)).len() == 41);
    }

    #[test]
    fn the_next_start_has_the_one_in_the_background_stop() {
        let at = Scratch::new("later");
        let folder = at.0.clone();
        stop_later(&folder);
        let lock = held(&folder.join(LOCK)).unwrap();
        assert!(held(&folder.join(LOCK)).is_none());
        let stop = folder.join(STOP);
        let other = std::thread::spawn(move || {
            while !stop.exists() {
                std::thread::sleep(Duration::from_millis(20));
            }
            drop(lock);
        });
        stop_later(&folder);
        other.join().unwrap();
        assert!(held(&folder.join(LOCK)).is_some() && !folder.join(STOP).exists());
    }
}
