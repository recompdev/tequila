//! The end of the game (docs/PC_SYSTEM.md, "The end").
//!
//! The player closes the window, the game ends itself or begins anew, or something in it breaks. In each case what it wants kept has to be on
//! disk and what the gamepads do has to stop; then the process goes at once, with all of its threads as they are: nothing of theirs is
//! taken down, for they run until the last moment.
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessId, INFINITE, SetEvent, TerminateProcess, WaitForSingleObject};

use super::imports::Ours;
use super::tasks::lock;
use super::{saves, text};

/// How long the engine may take to put itself aside, and how long the saves may. (They wait for others: [`super::patience`].)
const ASIDE: Duration = Duration::from_secs(1);
const SAVES: Duration = Duration::from_secs(8);
/// How long anything else that is told of the end may take. What it needs may be held by a thread or a driver that never comes back, and the game would
/// stay behind without a window: the next start then finds it running.
const REST: Duration = Duration::from_secs(3);
/// How long a crash may take to be written down and reported to Windows before the process is ended all the same, and the code it has then
/// (`STATUS_UNSUCCESSFUL`: what crashed is in the log).
const CRASHES: Duration = Duration::from_secs(60);
const CRASHED: u32 = 0xc000_0001;

pub(super) fn imports() -> Vec<Ours> {
    const NOTICES: [&str; 2] = ["api-ms-win-core-psm-appnotify-l1-1-0.dll", "api-ms-win-core-psm-appnotify-l1-1-1.dll"];
    const RUNTIME: &str = "api-ms-win-crt-runtime-l1-1-0.dll";
    const DEBUG: &str = "api-ms-win-core-debug-l1-1-0.dll";
    vec![
        (NOTICES[0], "RegisterAppStateChangeNotification", when_put_aside as *const () as usize),
        (NOTICES[0], "UnregisterAppStateChangeNotification", no_longer as *const () as usize),
        (NOTICES[1], "RegisterAppConstrainedChangeNotification", never as *const () as usize),
        (NOTICES[1], "UnregisterAppConstrainedChangeNotification", no_longer as *const () as usize),
        (RUNTIME, "exit", leave as *const () as usize),
        (RUNTIME, "abort", given_up as *const () as usize),
        (RUNTIME, "terminate", given_up as *const () as usize),
        ("api-ms-win-core-processthreads-l1-1-0.dll", "TerminateProcess", terminate as *const () as usize),
        ("api-ms-win-core-errorhandling-l1-1-0.dll", "SetUnhandledExceptionFilter", filter as *const () as usize),
        (DEBUG, "OutputDebugStringA", said as *const () as usize),
    ]
}

/// Where the engine writes to address nought on purpose, to end itself: when it has made no progress for half a minute ([`super::window`]). The first
/// is a routine that the thread with the clock calls before it would do so itself, at the next two. Parts of the engine that take long put routines of
/// their own in its place: the last four.
const STOOD_STILL: [usize; 7] = [0x23C_F683, 0x221_5C35, 0x221_5DA9, 0x258_B000, 0x29E_0880, 0x390_E0C0, 0x402_AC70];

fn stood_still(rva: usize) -> bool {
    STOOD_STILL.contains(&rva)
}

/// Ours has its say when the game ends without being asked.
pub(super) fn install() {
    larp_loader::before_a_crash_ends_it(crashed);
}

/// The process is about to end, for the code at `at` crashed. What was handed in to be saved still goes to disk, and nothing goes on shaking.
fn crashed(at: usize) {
    // (First of all: anything behind this may wait for what the thread that crashed holds.)
    let _ = std::thread::Builder::new().name("pc-crashed".into()).spawn(|| {
        std::thread::sleep(CRASHES);
        gone(CRASHED);
    });
    // (The thread that ends the game only looks at the clock. What the others wait for is what one wants to know.)
    if stood_still(at.wrapping_sub(super::base())) {
        tracing::error!("the game has stood still for half a minute and ends itself; this is where its threads are:");
        larp_loader::dump_stacks();
    }
    crate::render::crashed(&larp_loader::locate(at));
    within(Duration::from_secs(4), last_things);
}

/// Has a thread of its own do it, and waits so long for that at the most: whoever crashed may hold what it needs. Whether it was done.
fn within(time: Duration, f: impl FnOnce() + Send + 'static) -> bool {
    let (done, ready) = mpsc::channel();
    let f = move || {
        f();
        let _ = done.send(());
    };
    std::thread::Builder::new().name("pc-end".into()).spawn(f).is_ok() && ready.recv_timeout(time).is_ok()
}

/// What else is to stop at the end: gamepads that shake.
static STOPS: OnceLock<fn()> = OnceLock::new();
pub(super) fn stops(stop: fn()) {
    let _ = STOPS.set(stop);
}

// ---- The engine's side -------------------------------------------------------------------------------------------------------------------

/// The engine's routine for the console's notice that a game is put aside (1) or goes on (0).
type Routine = extern "system" fn(aside: u8, context: usize);
static ROUTINES: Mutex<Vec<(u64, Routine, usize)>> = Mutex::new(Vec::new());
static NUMBER: AtomicU64 = AtomicU64::new(1);

extern "system" fn when_put_aside(routine: Option<Routine>, context: usize, out: *mut u64) -> u32 {
    const REFUSED: u32 = 87;
    let (Some(routine), false) = (routine, out.is_null()) else { return REFUSED };
    let number = NUMBER.fetch_add(1, Relaxed);
    lock(&ROUTINES).push((number, routine, context));
    // SAFETY: the engine's place for it.
    unsafe { out.write(number) };
    0
}

/// (A PC takes nothing away from a game that is not in front.)
extern "system" fn never(_: usize, _: usize, out: *mut u64) -> u32 {
    if !out.is_null() {
        // SAFETY: as above.
        unsafe { out.write(NUMBER.fetch_add(1, Relaxed)) };
    }
    0
}

extern "system" fn no_longer(number: u64) {
    lock(&ROUTINES).retain(|routine| routine.0 != number);
}

// ---- The end -----------------------------------------------------------------------------------------------------------------------------

/// Ends the game: it is told, its saves go to disk, and the process ends. Returns at once; a second wish changes nothing.
pub fn end(why: &str) {
    end_then(why, || {});
}

/// The same, and `then` right before the process is gone.
fn end_then(why: &str, then: impl FnOnce() + Send + 'static) {
    static ENDS: AtomicBool = AtomicBool::new(false);
    if ENDS.swap(true, AcqRel) {
        return;
    }
    tracing::info!("the game ends: {why}");
    // (Not on the thread that asks: the engine may wait for that one while it puts itself aside.)
    let end = move || {
        let routines = lock(&ROUTINES).clone();
        let (done, ready) = mpsc::channel();
        let told = move || {
            for (_, routine, context) in routines {
                routine(1, context);
            }
            let _ = done.send(());
        };
        if std::thread::Builder::new().name("pc-aside".into()).spawn(told).is_ok() && ready.recv_timeout(ASIDE).is_err() {
            tracing::info!("the engine did not put itself aside in time");
        }
        in_good_order();
        last_things();
        then();
        gone(0);
    };
    if std::thread::Builder::new().name("pc-end".into()).spawn(end).is_err() {
        gone(1);
    }
}

fn in_good_order() {
    if !within(REST, crate::render::streamline::ended_in_good_order) {
        tracing::warn!("Streamline was not told of the end in time");
    }
}

fn last_things() {
    if !saves::settle(SAVES) {
        tracing::warn!("saves: not everything handed in is on disk yet, and the game ends");
    }
    if let Some(&stop) = STOPS.get()
        && !within(REST, stop)
    {
        tracing::warn!("the gamepads did not stop in time, and the game ends");
    }
}

/// The process ends at once. (In good order the drivers in it would clean up first: that takes seconds, is of no use to anybody, and may fail.)
pub(crate) fn gone(code: u32) -> ! {
    // TerminateProcess bypasses the profile runtime's normal exit handler.
    if let Some(result @ (..0 | 1..)) = larp_core::pgo::write_profile() {
        tracing::warn!(result, "could not flush the LLVM profile before termination");
    }
    larp_core::logging::written();
    // SAFETY: this process; nothing runs on after it.
    unsafe { TerminateProcess(GetCurrentProcess(), code) };
    unreachable!("the process has ended")
}

/// The game ends itself.
extern "system" fn leave(code: i32) -> ! {
    tracing::info!("the game ends itself ({code}), asked at {}", from());
    if code == 0 {
        in_good_order();
    }
    last_things();
    gone(code as u32)
}

extern "system" fn terminate(process: HANDLE, code: u32) -> i32 {
    // SAFETY: plain questions about a handle of the game's.
    let own = unsafe { GetProcessId(process) } == std::process::id();
    if own {
        leave(code as i32);
    }
    // SAFETY: as the game wants it.
    unsafe { TerminateProcess(process, code) }
}

/// The game or a library of it cannot go on.
extern "system" fn given_up() -> ! {
    const ABORTED: u32 = 3;
    larp_loader::log_crash(&format!("the game gave up, at {}", from()));
    last_things();
    gone(ABORTED)
}

/// The card stopped answering: what is known of that is written down, and the game ends with Direct3D's `code` for it, by which the launcher tells the
/// player (and has the next start note what the card is at).
pub(crate) fn lost(what: &str, code: u32) -> ! {
    tracing::error!("{}: {what}", crate::session::LOST);
    larp_loader::log_crash(&format!("larp: host GPU failure: {what}"));
    last_things();
    gone(code)
}

/// Who called whoever calls this, in the log's words.
fn from() -> String {
    let mut up = [std::ptr::null_mut::<c_void>(); 4];
    // SAFETY: room for as many as asked for.
    let n = unsafe { windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(2, 4, up.as_mut_ptr(), std::ptr::null_mut()) };
    up[..usize::from(n)].iter().map(|&at| larp_loader::locate(at as usize)).collect::<Vec<_>>().join(" < ")
}

/// The game's own reporter of crashes would send them somewhere: it is kept, and never called. (Ours writes them down.)
extern "system" fn filter(theirs: usize) -> usize {
    static THEIRS: AtomicUsize = AtomicUsize::new(0);
    THEIRS.swap(theirs, AcqRel)
}

/// What the game tells a debugger is kept for the report of a crash.
extern "system" fn said(line: *const c_char) {
    if let Some(line) = text(line) {
        larp_loader::note_title_output(&line);
    }
}

// ---- Processes of ours -------------------------------------------------------------------------------------------------------------------

/// `windows-sys` has these behind a feature that nothing else here needs.
mod job {
    use windows_sys::Win32::Foundation::HANDLE;

    pub(super) const EXTENDED_LIMITS: i32 = 9;
    pub(super) const KILL_ON_JOB_CLOSE: u32 = 0x2000;

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`.
    #[repr(C)]
    #[derive(Default)]
    pub(super) struct Limits {
        pub(super) times: [i64; 2],
        pub(super) flags: u32,
        pub(super) working_set: [usize; 2],
        pub(super) processes: u32,
        pub(super) affinity: usize,
        pub(super) classes: [u32; 2],
        pub(super) counters: [u64; 6],
        pub(super) memory: [usize; 4],
    }
    const _: () = assert!(size_of::<Limits>() == 144 && std::mem::offset_of!(Limits, flags) == 16 && std::mem::offset_of!(Limits, counters) == 64);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub(super) fn CreateJobObjectW(security: *const std::ffi::c_void, name: *const u16) -> HANDLE;
        pub(super) fn SetInformationJobObject(job: HANDLE, class: i32, of: *const std::ffi::c_void, bytes: u32) -> i32;
        pub(super) fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> i32;
    }
}

/// Has a process and all it starts end when this is dropped or when this process ends, whichever way that happens: Windows closes the job's only handle
/// then. (As `apps/larp`'s `native/follow.rs` has it.)
pub(crate) struct Bound(HANDLE);
// SAFETY: a number for something of Windows' that any thread may use.
unsafe impl Send for Bound {}

impl Bound {
    pub(crate) fn new(child: &std::process::Child) -> std::io::Result<Bound> {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: a job of our own that no other process has a handle of, told one thing by the structure for it, and the child's own handle.
        unsafe {
            let job = job::CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let bound = Bound(job);
            let limits = job::Limits { flags: job::KILL_ON_JOB_CLOSE, ..Default::default() };
            if job::SetInformationJobObject(job, job::EXTENDED_LIMITS, (&raw const limits).cast(), size_of_val(&limits) as u32) == 0
                || job::AssignProcessToJobObject(job, child.as_raw_handle()) == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(bound)
        }
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        unsafe { CloseHandle(self.0) };
    }
}

// ---- Anew --------------------------------------------------------------------------------------------------------------------------------

/// For the new process: a handle of the one before it, which has to be gone first.
const AFTER: &str = "TEQUILA_AFTER";

/// Handles of the `tequila.exe` that started this program and stays until the game is over, and of an event it looks at then (apps/larp/src/native/follow.rs).
/// A game begun anew inherits them.
const STARTER: &str = "TEQUILA_STARTER";
/// For a `tequila.exe` started from here: the player wants the classic version.
const CLASSIC: &str = "TEQUILA_CLASSIC";

fn starter() -> Option<[usize; 2]> {
    let handles = std::env::var(STARTER).ok()?;
    let (process, event) = handles.split_once(',')?;
    Some([process.parse().ok()?, event.parse().ok()?])
}

/// The launcher knows only the `tequila.exe` that started this program, and ends that one to stop the game: the game then ends too, and what was handed in
/// to be saved is saved.
pub(crate) fn ends_with_its_start() {
    let Some([process, _]) = starter() else { return };
    let waits = move || {
        // SAFETY: a handle this process inherited to wait for; if it is none, the call says so.
        if unsafe { WaitForSingleObject(process as HANDLE, INFINITE) } == WAIT_OBJECT_0 {
            end("the tequila.exe that started it was ended");
        }
    };
    if let Err(e) = std::thread::Builder::new().name("pc-starter".into()).spawn(waits) {
        tracing::warn!("the game would go on after its launcher stops it: {e}");
    }
}

/// `new` is a `tequila.exe`, for the classic version. The one that started this program takes that over, if it is still there; `new` finds that
/// out for itself. What was only meant for this program is not handed on.
fn goes_classic(new: &mut std::process::Command) {
    if let Some([_, event]) = starter() {
        // SAFETY: an event this process inherited; if it is none, the call says so.
        unsafe { SetEvent(event as HANDLE) };
    }
    for name in ["LARP_LOG_FILE", "LARP_PC_RENDER_PREPARE", AFTER] {
        new.env_remove(name);
    }
    new.env(CLASSIC, "1").env("LARP_ENGINE", "classic");
}

/// The first name after this one's that no log has: `x.log`, `x-again2.log`, `x-again3.log`.
fn next_log(log: &std::path::Path) -> Option<std::path::PathBuf> {
    let stem = log.file_stem()?.to_str()?;
    let first = stem.rsplit_once("-again").filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(stem, |(first, _)| first);
    (2..1000).map(|n| log.with_file_name(format!("{first}-again{n}.log"))).find(|next| !next.exists())
}

/// `new` begins once this process is gone: the two must not have the same files.
pub(crate) fn waits_for_us(new: &mut std::process::Command) {
    let mut this: HANDLE = std::ptr::null_mut();
    // SAFETY: a handle of this process that the new one inherits.
    let handed = unsafe {
        let own = GetCurrentProcess();
        DuplicateHandle(own, own, own, &mut this, 0, 1, DUPLICATE_SAME_ACCESS) != 0
    };
    // (Its log would be written over this one's, which may be the one that matters.)
    if let Some(log) = std::env::var_os("LARP_LOG_FILE").and_then(|log| next_log(std::path::Path::new(&log))) {
        new.env("LARP_LOG_FILE", log);
    }
    let own = std::env::current_exe().is_ok_and(|own| own == std::path::Path::new(new.get_program()));
    if !own {
        goes_classic(new);
    }
    if handed {
        // (The classic version has another name for it, and would hand ours on to a process that has no such handle.)
        new.env_remove(AFTER).env(if own { AFTER } else { "LARP_RELAUNCHED_FROM" }, (this as usize).to_string());
    }
}

/// The game ends and begins anew with other arguments. (The program is the one that runs, whatever the console's name for it.)
pub(super) fn anew(_program: &str, arguments: &str) {
    use std::os::windows::process::CommandExt;
    let arguments = arguments.to_owned();
    begin_anew("it begins anew", move |new| {
        new.raw_arg(&arguments);
    });
}

/// The player wants the game to begin again, as it was started, but with these variables and without those.
pub(crate) fn again(with: Vec<(&'static str, String)>, without: Vec<String>) {
    begin_anew("the player has it begin again", move |new| {
        new.args(std::env::args_os().skip(1));
        without.iter().for_each(|name| {
            new.env_remove(name);
        });
        new.envs(with);
    });
}

fn begin_anew(why: &str, with: impl FnOnce(&mut std::process::Command) + Send + 'static) {
    end_then(why, move || {
        let begun = std::env::current_exe().and_then(|exe| {
            let mut new = std::process::Command::new(exe);
            // (What the menu's rows set is read from its file again; left there, it would count as the player's own.)
            crate::panels::set_by_rows().into_iter().for_each(|name| _ = new.env_remove(name));
            with(&mut new);
            waits_for_us(&mut new);
            new.spawn()
        });
        if let Err(e) = begun {
            tracing::error!("the game could not begin anew: {e}");
        }
    });
}

/// In a game begun anew: waits until the one before is gone, for the two must not have the same files.
pub fn after_the_one_before() {
    const AT_MOST: u32 = 30_000;
    let Some(before) = std::env::var(AFTER).ok().and_then(|handle| handle.parse::<usize>().ok()) else { return };
    // SAFETY: the process has one thread yet; the handle was inherited for this.
    unsafe {
        std::env::remove_var(AFTER);
        WaitForSingleObject(before as HANDLE, AT_MOST);
        CloseHandle(before as HANDLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tequila.exe+0x23cf683 (write 0x0)`, as the reports of v0.8.0 and v0.8.1 have it, is no crash like any other: the log then gets the threads.
    #[test]
    fn a_game_that_stood_still_is_known_by_where_it_ends_itself() {
        assert!(stood_still(0x23C_F683));
        assert!(!stood_still(0x23C_F68E) && !stood_still(0));
    }

    /// In the program itself: each of them is such a write, and there is no other.
    #[test]
    #[ignore = "set TEQUILA_TEST_PROGRAM to the player's program"]
    fn every_place_where_the_engine_ends_itself_is_known() {
        const WRITES_TO_NOUGHT: [u8; 7] = [0xC7, 0x04, 0x25, 0, 0, 0, 0]; // mov dword ptr [0], ...
        let file = std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").expect("TEQUILA_TEST_PROGRAM")).unwrap();
        assert_eq!(blake3::hash(&file).to_hex().as_str(), crate::title::BUILD, "another build of the game");
        let info = larp_pe::ImageInfo::parse(&file).unwrap();
        for place in STOOD_STILL {
            let at = info.rva_to_file_offset(place as u32).unwrap() as usize;
            assert_eq!(file[at..at + 7], WRITES_TO_NOUGHT, "+{place:#x}");
        }
        assert_eq!(file.windows(7).filter(|w| *w == WRITES_TO_NOUGHT).count(), STOOD_STILL.len());
    }

    /// What crashed may never let go of a lock.
    #[test]
    fn the_end_waits_for_a_while_only() {
        let held = std::sync::Arc::new(Mutex::new(false));
        let mine = held.lock().unwrap();
        let theirs = held.clone();
        let began = std::time::Instant::now();
        assert!(!within(Duration::from_millis(60), move || *theirs.lock().unwrap() = true));
        assert!(began.elapsed() < Duration::from_secs(5) && !*mine);
        drop(mine);
        assert!(within(Duration::from_secs(20), || ()));
    }

    /// Whoever holds the job may be ended in any way: here the process in the middle is, and the one it started goes with it.
    #[test]
    fn a_bound_process_ends_with_whoever_started_it() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        const MIDDLE: &str = "TEQUILA_TEST_BOUND";
        let waits = || Command::new("ping").args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        if std::env::var_os(MIDDLE).is_some() {
            let child = waits();
            let _bound = Bound::new(&child).unwrap();
            println!("\nstarted {}", child.id());
            std::thread::sleep(Duration::from_secs(60));
            return;
        }
        let mut child = waits();
        let bound = Bound::new(&child).unwrap();
        assert!(child.try_wait().unwrap().is_none());
        // (Windows gives it the code 0 then, as if it had ended by itself.)
        let began = std::time::Instant::now();
        drop(bound);
        child.wait().unwrap();
        assert!(began.elapsed() < Duration::from_secs(10));

        let mut middle = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "system::ending::tests::a_bound_process_ends_with_whoever_started_it", "--nocapture"])
            .env(MIDDLE, "1").stdout(Stdio::piped()).spawn().unwrap();
        let id = BufReader::new(middle.stdout.take().unwrap()).lines().find_map(|line| line.unwrap().strip_prefix("started ")?.parse::<u32>().ok()).unwrap();
        // SAFETY: a plain request, and waits for what it gave.
        unsafe {
            use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
            let last = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
            assert!(!last.is_null() && WaitForSingleObject(last, 0) != WAIT_OBJECT_0);
            middle.kill().unwrap();
            middle.wait().unwrap();
            assert_eq!(WaitForSingleObject(last, 10_000), WAIT_OBJECT_0);
            CloseHandle(last);
        }
    }

    #[test]
    fn the_engines_routines_are_kept_until_it_takes_them_back() {
        extern "system" fn routine(_: u8, _: usize) {}
        let mut number = 0;
        assert_eq!(when_put_aside(None, 0, &mut number), 87);
        assert_eq!(when_put_aside(Some(routine), 7, std::ptr::null_mut()), 87);
        assert_eq!(when_put_aside(Some(routine), 7, &mut number), 0);
        assert!(number != 0 && lock(&ROUTINES).iter().any(|r| r.0 == number && r.2 == 7));
        no_longer(number);
        assert!(!lock(&ROUTINES).iter().any(|r| r.0 == number));
        let mut other = 0;
        assert_eq!(never(1, 2, &mut other), 0);
        assert!(other > number);
    }

    #[test]
    fn a_tequila_started_for_the_classic_version_is_told_so() {
        let of = |new: &std::process::Command, name: &str| new.get_envs().find(|(k, _)| *k == name).map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned()));
        let mut classic = std::process::Command::new("tequila.exe");
        waits_for_us(&mut classic);
        assert_eq!((of(&classic, CLASSIC), of(&classic, "LARP_ENGINE")), (Some(Some("1".into())), Some(Some("classic".into()))));
        assert!(of(&classic, "LARP_RELAUNCHED_FROM").flatten().is_some());
        assert_eq!((of(&classic, AFTER), of(&classic, "LARP_LOG_FILE")), (Some(None), Some(None)));
        let mut own = std::process::Command::new(std::env::current_exe().unwrap());
        waits_for_us(&mut own);
        assert!(of(&own, AFTER).flatten().is_some() && of(&own, CLASSIC).is_none() && of(&own, "LARP_RELAUNCHED_FROM").is_none());
    }

    #[test]
    fn the_games_reporter_is_kept_and_given_back() {
        assert_eq!(filter(5), 0);
        assert_eq!(filter(6), 5);
        assert_eq!(filter(0), 6);
    }

    #[test]
    fn who_asked_can_be_said() {
        assert!(!from().is_empty());
    }
}
