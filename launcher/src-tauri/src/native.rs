//! The native version: the game as a Windows program of its own, which `tequila.exe` makes in the
//! folder `native` beside itself and starts (`apps/larp/src/native.rs`). `tequila.exe` may exit
//! while that program goes on, so the launcher looks for the program itself.
//!
//! The program is found by where it lies, not by its name alone: it is called `tequila.exe` too.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::ExitStatus,
    time::{Duration, Instant},
};

use anyhow::{Result, bail, ensure};
use serde::Serialize;

use crate::config::Config;

pub const FOLDER: &str = "native";
/// The game's program, as `tequila.exe` names it.
pub const PROGRAM: &str = "tequila.exe";
pub const MAKER: &str = "tequila-native.exe";
const LIBRARY: &str = "tequila_native.dll";
/// What a release brings, from the folder of `tequila.exe`, with `/`. (Microsoft's Direct3D runtime lies where the
/// program asks Windows to look for it.)
pub const SHIPPED: [&str; 3] = [
    "native/tequila_native.dll",
    "native/tequila-native.exe",
    "native/D3D12/D3D12Core.dll",
];
/// Optional runtime libraries shipped beside the native engine when bundled (e.g. DirectStorage 1.4.0 for Fast-Stream Cache).
pub const OPTIONAL_SHIPPED: [&str; 2] = [
    "native/dstorage.dll",
    "native/dstoragecore.dll",
];

const PACK: &str = "render.pack";
/// What the pack step could not make: names of shaders, nothing of the game itself.
pub const MISSING_LIST: &str = "render.pack.missing.txt";
/// What a native start makes from the game's files. All of it is made again when it is missing.
const MADE: [&str; 7] = [
    PACK,
    "render.pack.from",
    MISSING_LIST,
    "render.pipelines",
    "render.pipelines.from",
    PROGRAM,
    "prepared.txt",
];
/// Where the pack step keeps what it has so far.
const WORK: &str = "making";
/// Held open by the process that goes on making pipelines behind the last game, and the file
/// that asks it to stop (`apps/larp/src/native/prepare.rs`).
const LATER_LOCK: &str = "preparing.lock";
const LATER_STOP: &str = "preparing.stop";
/// The room the steps ask for on their disks before they begin (`making.rs`, `prepare.rs`), the one for the programs at
/// every start, and what each wants left over beside it (`SPARE` in `apps/larp/src/native.rs`).
const PACK_ROOM: u64 = 3 << 30;
const PIPELINE_ROOM: u64 = 3 << 30;
const PROGRAMS_ROOM: u64 = 512 << 20;
const SPARE: u64 = 4 << 30;

/// The build of the game the native program is made from: the BLAKE3 of its executable (`native/`'s `title::BUILD`).
pub const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// What `tequila.exe` says before the reason it does not start the game. (Up to 2.0.0-legacy the classic version started then.)
pub const NOT_USED: &str = "native: not used:";
/// So long the game may take to end by itself once its `tequila.exe` is gone: one second for the engine, eight for the
/// saves (`native/`'s `system::ending`), and some to spare. Preparation takes longer: its compiler has 12 seconds to stop
/// and five more to be gone (`PATIENCE` and `LEAVES` in `native/`'s `render::prepare`). It is ended only after that.
pub const ENDS_WITHIN: Duration = Duration::from_secs(20);

/// So long Windows may take to remove the process of a game that has ended: its memory, several GB, is given back first.
/// One whose threads wait in the graphics driver for a card that never finishes stays for good.
pub const LET_GO_WITHIN: Duration = Duration::from_secs(15);

pub const RUNNING: &str = "The native game is still running. Close it first.";
/// A `tequila.exe` has ended and is still there. Most are gone a moment later; nobody can say at once which are not.
pub const LEAVING: &str = "The last game has ended, but Windows has not removed its process yet. Wait a moment and try again. If this message stays, save your work and restart Windows.";
/// A run that ended like that and was still there after [`LET_GO_WITHIN`].
pub const STUCK: &str = "The game has ended, but Windows cannot remove its process. The graphics driver is probably still holding it. Save your work and restart Windows before you play again: Task Manager cannot end it either.";

/// Nothing may begin, or change the game's files, while a game runs, nor while one that has ended is still there.
pub fn none_runs() -> Result<()> {
    allowed(game(None).is_some_and(|game| game.left().is_none()), leaving)
}

/// Whether a game of `folder` runs, and has not ended: one that began anew does beside the one before it.
pub fn lives(folder: &Path) -> bool {
    game(Some(folder)).is_some_and(|game| game.left().is_none())
}

fn allowed(running: bool, leaving: impl FnOnce() -> bool) -> Result<()> {
    ensure!(!running, RUNNING);
    ensure!(!leaving(), LEAVING);
    Ok(())
}

/// Since when a process that has ended is still there.
#[derive(Default)]
pub struct Leaves(Option<(u32, Instant)>);

impl Leaves {
    /// `left`: how the process `pid` ended, if it has and is still there. The same once that has lasted too long.
    pub fn stuck(&mut self, pid: u32, left: Option<ExitStatus>, now: Instant) -> Option<ExitStatus> {
        if left.is_none() {
            self.0 = None;
            return None;
        }
        let since = self.0.filter(|&(of, _)| of == pid).map_or(now, |(_, since)| since);
        self.0 = Some((pid, since));
        left.filter(|_| now.saturating_duration_since(since) >= LET_GO_WITHIN)
    }
}

/// The native log's name goes by that of `tequila.exe`'s own (`<name>-native.log`).
pub const START_LOG: &str = "tequila.log";

/// The folder of the native version beside `exe` (`tequila.exe`).
pub fn folder(exe: &Path) -> Option<PathBuf> {
    exe.parent().filter(|dir| dir.is_absolute()).map(|dir| dir.join(FOLDER))
}

/// Whether `path` is the game's program of a native folder: `native\tequila.exe` with its maker or library beside it.
fn is_program(path: &Path) -> bool {
    let named = |part: Option<&std::ffi::OsStr>, want: &str| {
        part.and_then(|p| p.to_str()).is_some_and(|p| p.eq_ignore_ascii_case(want))
    };
    let Some(dir) = path.parent() else { return false };
    named(path.file_name(), PROGRAM)
        && named(dir.file_name(), FOLDER)
        && (dir.join(MAKER).is_file() || dir.join(LIBRARY).is_file())
}

/// Whether a program of ours (`native/`'s `system::program`) was made from this build of the game: its section
/// `.pcdata` begins with a mark and the BLAKE3 of the original.
fn is_made_from(program: &Path, build: &str) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let read = |at: u64, bytes: &mut [u8]| -> io::Result<()> {
        let mut file = fs::File::open(program)?;
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(bytes)
    };
    let hash = || -> Option<String> {
        let mut start = [0; 0x40];
        read(0, &mut start).ok()?;
        let pe = u64::from(u32::from_le_bytes(start[0x3c..].try_into().ok()?));
        let mut header = [0; 24];
        read(pe, &mut header).ok()?;
        if !start.starts_with(b"MZ") || !header.starts_with(b"PE\0\0") {
            return None;
        }
        let word = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
        let mut sections = vec![0; usize::from(word(6)) * 40];
        read(pe + 24 + u64::from(word(20)), &mut sections).ok()?;
        let ours = sections.chunks(40).find(|section| section.starts_with(b".pcdata\0"))?;
        let mut kept = [0; 40];
        read(u64::from(u32::from_le_bytes(ours[20..24].try_into().ok()?)), &mut kept).ok()?;
        kept.starts_with(b"HUSTLER2").then(|| kept[8..].iter().map(|byte| format!("{byte:02x}")).collect())
    };
    hash().is_some_and(|hash| hash == build)
}

/// Whether the process is a native game of the build the launcher's offsets are for.
pub fn is_of_known_build(pid: u32) -> bool {
    sys::program(pid).is_some_and(|program| is_made_from(&program, BUILD))
}

/// What `tequila.exe` was started as, from its command line, when it only prepares something for the native version.
fn is_helper(command_line: &str) -> bool {
    // (The program's own path may hold spaces, and is quoted then.)
    let rest = match command_line.trim_start().strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map_or("", |(_, rest)| rest),
        None => command_line.trim_start().split_once(char::is_whitespace).map_or("", |(_, rest)| rest),
    };
    rest.trim_start().trim_start_matches('"').starts_with("native-")
}

/// A value the native game's menu keeps in `settings.ini` that the launcher has no row for.
fn kept(config: &Config, key: &str) -> Option<String> {
    let text = fs::read_to_string(config.paths.data_dir.join("7952987A").join("settings.ini")).ok()?;
    text.lines().rev().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().to_owned())
    })
}

/// The variables a native start needs beside those every launch sets: what the classic engine is given as arguments,
/// which the native program does not see, and a log.
pub fn environment(config: &Config, logs: &Path, inherited_log: Option<PathBuf>) -> Vec<(&'static str, String)> {
    let launch = &config.launch;
    let mut set = vec![("LARP_CONSOLE", launch.console.clone())];
    for (name, value) in [
        ("LARP_STREAM_BUDGET_MB", launch.stream_budget),
        ("LARP_CARD_BUDGET_MB", launch.card_budget),
    ] {
        if let Some(value) = value {
            set.push((name, value.to_string()));
        }
    }
    // ("all", which leaves out the menu's moving pictures too, is only to be chosen in the game's own menu.)
    if launch.skip_intro && kept(config, "skip_intro").is_none_or(|v| !v.eq_ignore_ascii_case("all")) {
        set.push(("LARP_SKIP_INTRO", "on".into()));
    }
    if launch.pad_menu
        && let Some(chord) = crate::config::pad_chord(&launch.pad_menu_chord).filter(|chord| !chord.is_empty())
    {
        set.push(("LARP_PAD_MENU_CHORD", chord));
    }
    if !launch.rdna2_shadow_fix {
        set.push(("LARP_RDNA2_BENT_CONES", "0".into()));
        set.push(("LARP_RDNA2_NIGHT_SHADOWS", "0".into()));
    }
    // Native defaults to on. Leave an inherited troubleshooting override intact.
    if !launch.fast_startup {
        set.push(("LARP_FAST_STARTUP", "0".into()));
    }
    if inherited_log.is_none() {
        set.push(("LARP_LOG_FILE", logs.join(START_LOG).to_string_lossy().into_owned()));
    }
    set
}

/// The native program's log for a start whose own log is `start_log`.
pub fn log_beside(start_log: &Path) -> PathBuf {
    let stem = start_log.file_stem().unwrap_or_default().to_string_lossy();
    start_log.with_file_name(format!("{stem}-native.log"))
}

/// The native logs beside `log`, newest first: its own, those of a game that started itself again (`-again2`, ...),
/// that of the start before (`-previous`) and that of the pipelines.
pub fn logs(log: &Path) -> Vec<PathBuf> {
    let (Some(dir), Some(stem)) = (log.parent(), log.file_stem().and_then(|s| s.to_str())) else { return Vec::new() };
    let mut found: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .and_then(|name| name.strip_suffix(".log")?.strip_prefix(stem))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
        .filter_map(|entry| {
            let about = entry.metadata().ok()?;
            Some((about.is_file().then(|| about.modified().ok())??, entry.path()))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, path)| path).collect()
}

/// The log a running native game writes: the newest that is one of a game's.
pub fn current_log(log: &Path) -> PathBuf {
    let again = format!("{}-again", log.file_stem().unwrap_or_default().to_string_lossy());
    logs(log)
        .into_iter()
        .find(|path| path == log || path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&again)))
        .unwrap_or_else(|| log.to_owned())
}

/// Before a start: the last log is kept once under another name, so nothing old is taken for the new game's.
pub fn put_logs_away(log: &Path) {
    let stem = log.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let previous = log.with_file_name(format!("{stem}-previous.log"));
    let again = format!("{stem}-again");
    let last = current_log(log);
    if last.is_file() {
        let _ = fs::rename(&last, &previous);
    }
    for path in logs(log) {
        if path == log || path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&again)) {
            let _ = fs::remove_file(path);
        }
    }
}

/// What the launcher shows of the native version.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub folder: PathBuf,
    /// Files of a release that are not there.
    pub missing: Vec<&'static str>,
    pub running: bool,
    /// Whether the pack is made.
    pub made: bool,
    /// Bytes of what native starts made in the folder, and of the pipelines in the cache.
    pub made_bytes: u64,
    pub pipeline_bytes: u64,
    /// Free bytes, and those still to come, on the folder's and the cache's disk.
    pub free_bytes: Option<u64>,
    /// (With the room that is to stay free.)
    pub needed_bytes: u64,
    pub cache_free_bytes: Option<u64>,
    pub cache_needed_bytes: u64,
}

impl State {
    /// The free and the needed bytes of a disk that lacks the room for what is still to be made.
    pub fn lacks_room(&self) -> Option<(u64, u64)> {
        [(self.free_bytes, self.needed_bytes), (self.cache_free_bytes, self.cache_needed_bytes)]
            .into_iter()
            .find_map(|(free, needed)| free.filter(|&free| free < needed).map(|free| (free, needed)))
    }
}

pub fn pipelines(cache: &Path) -> PathBuf {
    cache.join("pipelines").join("pc")
}

/// (Links are not followed: what they lead to is not ours.)
fn size(path: &Path) -> u64 {
    let Ok(about) = fs::symlink_metadata(path) else { return 0 };
    if about.is_dir() {
        fs::read_dir(path).into_iter().flatten().flatten().map(|entry| size(&entry.path())).sum()
    } else {
        about.len()
    }
}

/// What a start made in `folder`, whether there or not.
fn made(folder: &Path) -> Vec<PathBuf> {
    let part = |name: &str| MADE.iter().any(|made| name.starts_with(&format!("{made}."))) && name.ends_with(".part");
    let mut all: Vec<_> = MADE.iter().map(|name| folder.join(name)).collect();
    all.push(folder.join(WORK));
    all.extend(
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_str().is_some_and(part))
            .map(|entry| entry.path()),
    );
    all
}

/// The shaders and pipelines among what a start made in `folder`, whether there or not. (The program is none of them.)
pub fn made_shaders(folder: &Path) -> Vec<PathBuf> {
    let is_program = |path: &Path| path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(PROGRAM));
    made(folder).into_iter().filter(|path| !is_program(path)).collect()
}

pub fn state(config: &Config) -> Result<State> {
    let Some(folder) = folder(&config.paths.larp_exe) else { bail!("Select the TEQUILA executable (tequila.exe)") };
    let cache = &config.paths.cache_dir;
    let root = &folder.parent().unwrap_or(&folder).to_owned();
    let is_made = folder.join(PACK).is_file();
    let pipeline_bytes = if cache.is_absolute() { size(&pipelines(cache)) } else { 0 };
    let mut state = State {
        missing: SHIPPED.into_iter().filter(|name| !root.join(name).is_file()).collect(),
        running: running(),
        made: is_made,
        made_bytes: made(&folder).iter().map(|path| size(path)).sum(),
        pipeline_bytes,
        free_bytes: free(root),
        needed_bytes: SPARE + if is_made { PROGRAMS_ROOM } else { PACK_ROOM },
        cache_free_bytes: free(cache),
        cache_needed_bytes: if pipeline_bytes > 0 { 0 } else { SPARE + PIPELINE_ROOM },
        folder,
    };
    // One disk for both has to hold both, and keeps its room to spare once.
    if root.components().next() == cache.components().next() {
        let both = state.needed_bytes + state.cache_needed_bytes.saturating_sub(SPARE);
        (state.needed_bytes, state.cache_needed_bytes) = (both, both);
    }
    Ok(state)
}

/// Deletes what native starts made. The files of the release, saves and settings stay. Returns the bytes freed.
pub fn clean(config: &Config) -> Result<u64> {
    none_runs()?;
    clean_unless(config, false)
}

fn clean_unless(config: &Config, running: bool) -> Result<u64> {
    let Some(folder) = folder(&config.paths.larp_exe) else { bail!("Select the TEQUILA executable (tequila.exe)") };
    ensure!(!running, RUNNING);
    stop_later(&folder)?;
    let mut paths = made(&folder);
    if config.paths.cache_dir.is_absolute() {
        paths.push(pipelines(&config.paths.cache_dir));
    }
    let mut freed = 0;
    for path in paths {
        let Ok(about) = fs::symlink_metadata(&path) else { continue };
        let bytes = size(&path);
        let gone = if about.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        if let Err(error) = gone {
            bail!("Deleting {}: {error}", path.display());
        }
        freed += bytes;
    }
    Ok(freed)
}

/// Has the process that makes pipelines behind the last game stop, and waits for it: it holds `tequila.exe` and the
/// files of the folder.
pub fn stop_later(folder: &Path) -> Result<()> {
    let (lock, stop) = (folder.join(LATER_LOCK), folder.join(LATER_STOP));
    if !in_use(&lock) {
        return Ok(());
    }
    fs::write(&stop, b"")?;
    let began = Instant::now();
    while in_use(&lock) {
        if began.elapsed() > Duration::from_secs(30) {
            let _ = fs::remove_file(&stop);
            bail!("Pipelines are still being made in the background. Try again in a moment.");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = fs::remove_file(&stop);
    Ok(())
}

/// Whether another process has `path` open for itself alone.
fn in_use(path: &Path) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    fs::File::open(path).is_err_and(|e: io::Error| cfg!(windows) && e.raw_os_error() == Some(SHARING_VIOLATION))
}

pub use sys::{Game, at_work, free, game, has_left, helpers_of, is_helper_process, is_native_process, leaving, left, running, runs_twice};

#[cfg(windows)]
mod sys {
    use std::{
        ffi::c_void,
        io,
        os::windows::{
            ffi::{OsStrExt, OsStringExt},
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::ExitStatusExt,
        },
        path::{Path, PathBuf},
        process::ExitStatus,
    };

    use super::{PROGRAM, is_helper, is_program};

    const SNAPSHOT_PROCESSES: u32 = 2;
    const TERMINATE: u32 = 0x0001;
    const QUERY_LIMITED: u32 = 0x1000;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 258;
    /// `ProcessCommandLineInformation`: a `UNICODE_STRING` with its text behind it.
    const COMMAND_LINE: u32 = 60;

    #[repr(C)]
    struct Entry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        name: [u16; 260],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snap: isize, entry: *mut Entry) -> i32;
        fn Process32NextW(snap: isize, entry: *mut Entry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn QueryFullProcessImageNameW(process: *mut c_void, flags: u32, name: *mut u16, size: *mut u32) -> i32;
        fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
        fn GetExitCodeProcess(process: *mut c_void, code: *mut u32) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn GetDiskFreeSpaceExW(folder: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(process: *mut c_void, class: u32, to: *mut c_void, size: u32, used: *mut u32) -> i32;
    }

    /// The processes called `tequila.exe`: (process, parent).
    fn processes() -> Vec<(u32, u32)> {
        processes_named(PROGRAM)
    }

    /// Whether another process runs the program at `own`, which is this one's.
    pub fn runs_twice(own: &Path) -> bool {
        let Some(name) = own.file_name().and_then(|name| name.to_str()) else { return false };
        let others = processes_named(name).into_iter().filter(|(pid, _)| *pid != std::process::id());
        others.filter_map(|(pid, _)| program(pid)).any(|path| path.file_name() == own.file_name() && same(path.parent(), own.parent().unwrap_or(own)))
    }

    fn processes_named(program: &str) -> Vec<(u32, u32)> {
        // SAFETY: the snapshot is owned and closed here; the entry has its size written in it, as asked for.
        unsafe {
            let snap = CreateToolhelp32Snapshot(SNAPSHOT_PROCESSES, 0);
            if snap == 0 || snap == -1 {
                return Vec::new();
            }
            let _owned = OwnedHandle::from_raw_handle(snap as *mut c_void);
            let mut entry: Entry = std::mem::zeroed();
            entry.size = size_of::<Entry>() as u32;
            let mut found = Vec::new();
            let mut more = Process32FirstW(snap, &mut entry);
            while more != 0 {
                let len = entry.name.iter().position(|&c| c == 0).unwrap_or(entry.name.len());
                if String::from_utf16_lossy(&entry.name[..len]).eq_ignore_ascii_case(program) {
                    found.push((entry.pid, entry.parent));
                }
                more = Process32NextW(snap, &mut entry);
            }
            found
        }
    }

    fn open(pid: u32, access: u32) -> Option<OwnedHandle> {
        // SAFETY: a new handle of this process alone, owned from here on.
        unsafe {
            let handle = OpenProcess(access, 0, pid);
            (handle != 0).then(|| OwnedHandle::from_raw_handle(handle as *mut c_void))
        }
    }

    fn image(process: &OwnedHandle) -> Option<PathBuf> {
        let mut name = vec![0u16; 32768];
        let mut len = name.len() as u32;
        // SAFETY: room for as many characters as said.
        let known = unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), 0, name.as_mut_ptr(), &mut len) };
        (known != 0).then(|| std::ffi::OsString::from_wide(&name[..len as usize]).into())
    }

    fn command_line(process: &OwnedHandle) -> Option<String> {
        // (Eight byte steps: the structure begins with two lengths and holds a pointer.)
        let mut room = vec![0u64; 9 << 10];
        let bytes = size_of_val(&room[..]);
        let mut used = 0;
        // SAFETY: room for as many bytes as said; what comes back lies in it.
        let status = unsafe {
            NtQueryInformationProcess(process.as_raw_handle(), COMMAND_LINE, room.as_mut_ptr().cast(), bytes as u32, &mut used)
        };
        if status < 0 {
            return None;
        }
        let len = (room[0] & 0xffff) as usize;
        // The text is read by its place behind the structure rather than through the pointer in it.
        let start = (room[1] as usize).checked_sub(room.as_ptr() as usize)?;
        if start.checked_add(len)? > bytes || start % 2 != 0 {
            return None;
        }
        // SAFETY: `len` bytes from `start` are inside `room`, as checked above, and every value is a character.
        let text = unsafe { std::slice::from_raw_parts(room.as_ptr().cast::<u8>().add(start).cast::<u16>(), len / 2) };
        Some(String::from_utf16_lossy(text))
    }

    /// Where the program of a process lies.
    pub fn program(pid: u32) -> Option<PathBuf> {
        open(pid, QUERY_LIMITED).and_then(|p| image(&p))
    }

    pub fn is_native_process(pid: u32) -> bool {
        program(pid).is_some_and(|path| is_program(&path))
    }

    /// Whether the process is a `tequila.exe` that only prepares something for the native version.
    pub fn is_helper_process(pid: u32) -> bool {
        open(pid, QUERY_LIMITED).and_then(|p| command_line(&p)).is_some_and(|line| is_helper(&line))
    }

    /// A native game that runs. Holds the process: its number cannot go to another one meanwhile.
    pub struct Game {
        pub pid: u32,
        process: OwnedHandle,
    }

    impl Game {
        /// How it ended, if it has and Windows has not removed it yet: to whoever waits for it, it still runs.
        pub fn left(&self) -> Option<ExitStatus> {
            left(&self.process)
        }

        /// How it ended, if it has.
        pub fn ended(&self) -> io::Result<Option<ExitStatus>> {
            // SAFETY: a handle that is ours, with the rights for both.
            unsafe {
                if WaitForSingleObject(self.process.as_raw_handle(), 0) != WAIT_OBJECT_0 {
                    return Ok(None);
                }
                let mut code = 0;
                if GetExitCodeProcess(self.process.as_raw_handle(), &mut code) == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(ExitStatus::from_raw(code)))
            }
        }

        pub fn stop(&self) -> io::Result<()> {
            // (Windows refuses to end what has ended and is still there.)
            if self.ended()?.is_some() || self.left().is_some() {
                return Ok(());
            }
            // SAFETY: a handle that is ours; it may have ended since, which is as good.
            if unsafe { TerminateProcess(self.process.as_raw_handle(), 1) } == 0 {
                let why = io::Error::last_os_error();
                if self.ended()?.is_none() && self.left().is_none() {
                    return Err(why);
                }
            }
            Ok(())
        }
    }

    /// How a process ended that is still there. It has its exit code from the moment it ends; who waits for it is told
    /// once its last thread is gone, and a thread in a driver goes when the driver lets it.
    pub fn left(process: &impl AsRawHandle) -> Option<ExitStatus> {
        /// `STILL_ACTIVE`. (One that ends with this very code is taken for one that runs.)
        const RUNS: u32 = 259;
        let process = process.as_raw_handle().cast();
        let mut code = 0;
        // SAFETY: plain questions about a handle its owner keeps meanwhile, and a number to write to.
        let left = unsafe { GetExitCodeProcess(process, &mut code) != 0 && code != RUNS && WaitForSingleObject(process, 0) == WAIT_TIMEOUT };
        left.then(|| ExitStatus::from_raw(code))
    }

    /// Whether a `tequila.exe`, of either version, has ended and is still there.
    pub fn leaving() -> bool {
        processes().into_iter().any(|(pid, _)| has_left(pid))
    }

    pub fn has_left(pid: u32) -> bool {
        open(pid, QUERY_LIMITED | SYNCHRONIZE).is_some_and(|process| left(&process).is_some())
    }

    /// The native game that runs, of the folder `of` or of any; one that has ended and is still there only if there is no
    /// other. The same program also compiles pipelines, without a game: then it was started by a helper of `tequila.exe`.
    pub fn game(of: Option<&Path>) -> Option<Game> {
        let mut games = processes().into_iter().filter_map(|(pid, parent)| {
            let process = open(pid, QUERY_LIMITED | SYNCHRONIZE | TERMINATE)?;
            let path = image(&process)?;
            let ours = is_program(&path) && of.is_none_or(|folder| same(path.parent(), folder));
            (ours && !is_helper_process(parent)).then_some(Game { pid, process })
        });
        let first = games.next()?;
        if first.left().is_none() {
            return Some(first);
        }
        Some(games.find(|game| game.left().is_none()).unwrap_or(first))
    }

    fn same(dir: Option<&Path>, folder: &Path) -> bool {
        let whole = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        dir.is_some_and(|dir| whole(dir) == whole(folder))
    }

    /// Whether any native game runs, also one this launcher may not stop.
    pub fn running() -> bool {
        processes().into_iter().any(|(pid, parent)| is_native_process(pid) && !is_helper_process(parent))
    }

    /// Whether any `tequila.exe` of this install runs, the game's program in `folder` or the one that starts it, whatever
    /// it does: also those that only prepare something.
    pub fn at_work(folder: &Path) -> bool {
        processes().into_iter().filter_map(|(pid, _)| program(pid)).any(|path| {
            same(path.parent(), folder) || folder.parent().is_some_and(|root| same(path.parent(), root))
        })
    }

    /// What `tequila.exe` (`pid`) has started and still runs: the makers of the pack and of the pipelines. Not the game,
    /// which ends by itself when `tequila.exe` does.
    pub fn helpers_of(pid: u32) -> Vec<Game> {
        let all = processes();
        let mut family = vec![pid];
        while let Some(&(next, _)) = all.iter().find(|(p, parent)| family.contains(parent) && !family.contains(p)) {
            family.push(next);
        }
        let is_game = |pid: u32| {
            is_native_process(pid) && !all.iter().any(|&(p, parent)| p == pid && is_helper_process(parent))
        };
        family[1..]
            .iter()
            .filter(|&&pid| !is_game(pid))
            .filter_map(|&pid| Some(Game { pid, process: open(pid, QUERY_LIMITED | SYNCHRONIZE | TERMINATE)? }))
            .collect()
    }

    /// The bytes free for this user on the disk of `folder`, or of the nearest folder above it that is there.
    pub fn free(folder: &Path) -> Option<u64> {
        let there = folder.ancestors().find(|dir| dir.is_dir())?;
        let wide: Vec<u16> = there.as_os_str().encode_wide().chain([0]).collect();
        let mut bytes = 0;
        // SAFETY: a path with its end, and a number to write to; the other two are not asked for.
        let known = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut bytes, std::ptr::null_mut(), std::ptr::null_mut()) };
        (known != 0).then_some(bytes)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn processes_are_read_as_they_were_started() {
            let own = open(std::process::id(), QUERY_LIMITED).unwrap();
            assert_eq!(image(&own).unwrap().canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap());
            let line = command_line(&own).unwrap();
            assert!(line.contains("tequila"), "{line}");
            assert!(!is_helper_process(std::process::id()) && !is_native_process(std::process::id()));
        }

        #[test]
        fn a_process_is_followed_to_its_exit_code_and_stopped() {
            let run = |args: &[&str]| {
                let child = crate::process::command("cmd.exe").args(args).stdin(std::process::Stdio::piped()).spawn().unwrap();
                let game = Game { pid: child.id(), process: open(child.id(), QUERY_LIMITED | SYNCHRONIZE | TERMINATE).unwrap() };
                (child, game)
            };
            let (mut child, game) = run(&["/c", "exit 7"]);
            child.wait().unwrap();
            assert_eq!(game.ended().unwrap().unwrap().code(), Some(7));
            game.stop().unwrap();
            let (mut child, game) = run(&["/k"]);
            assert!(game.ended().unwrap().is_none());
            game.stop().unwrap();
            child.wait().unwrap();
            assert!(game.ended().unwrap().is_some());
        }

        #[test]
        fn a_process_that_ended_and_is_still_there_is_told_from_one_that_runs() {
            let run = || {
                let child = crate::process::command("cmd.exe").arg("/k").stdin(std::process::Stdio::piped()).spawn().unwrap();
                let game = Game { pid: child.id(), process: open(child.id(), QUERY_LIMITED | SYNCHRONIZE | TERMINATE).unwrap() };
                (child, game)
            };
            let (mut child, game) = run();
            let held = crate::native::tests_held::Held::new(child.id());
            assert!(game.left().is_none() && !has_left(child.id()), "it runs");
            game.stop().unwrap();
            held.ended(&child);
            assert!(game.ended().unwrap().is_none());
            assert_eq!(game.left().unwrap().code(), Some(1));
            assert!(has_left(child.id()));
            // (Windows denies the access by now.)
            // SAFETY: a handle that is the game's.
            assert_eq!(unsafe { TerminateProcess(game.process.as_raw_handle(), 1) }, 0);
            game.stop().unwrap();
            drop(held);
            child.wait().unwrap();
            assert_eq!(game.ended().unwrap().unwrap().code(), Some(1));
            assert!(game.left().is_none(), "it is gone");
        }

        #[test]
        fn free_room_is_that_of_the_nearest_folder() {
            let temp = tempfile::tempdir().unwrap();
            assert!(free(&temp.path().join("not/there")).unwrap() > 0);
        }
    }
}

#[cfg(not(windows))]
mod sys {
    use std::{
        io,
        path::{Path, PathBuf},
        process::ExitStatus,
    };

    pub struct Game {
        pub pid: u32,
    }

    impl Game {
        pub fn left(&self) -> Option<ExitStatus> {
            None
        }

        pub fn ended(&self) -> io::Result<Option<ExitStatus>> {
            Ok(None)
        }

        pub fn stop(&self) -> io::Result<()> {
            Ok(())
        }
    }

    pub fn program(_pid: u32) -> Option<PathBuf> {
        None
    }

    pub fn is_native_process(_pid: u32) -> bool {
        false
    }

    pub fn is_helper_process(_pid: u32) -> bool {
        false
    }

    pub fn game(_of: Option<&Path>) -> Option<Game> {
        None
    }

    pub fn running() -> bool {
        false
    }

    pub fn left<T>(_process: &T) -> Option<ExitStatus> {
        None
    }

    pub fn leaving() -> bool {
        false
    }

    pub fn has_left(_pid: u32) -> bool {
        false
    }

    pub fn runs_twice(_own: &Path) -> bool {
        false
    }

    pub fn at_work(_folder: &Path) -> bool {
        false
    }

    pub fn helpers_of(_pid: u32) -> Vec<Game> {
        Vec::new()
    }

    pub fn free(_folder: &Path) -> Option<u64> {
        None
    }
}

/// A process that ends and is still there, without a graphics driver: who debugs it does not answer.
#[cfg(all(test, windows))]
pub mod tests_held {
    use std::{os::windows::io::AsRawHandle, sync::mpsc, thread, time::{Duration, Instant}};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn DebugActiveProcess(pid: u32) -> i32;
        fn DebugSetProcessKillOnExit(kill: i32) -> i32;
        fn WaitForDebugEvent(event: *mut u64, milliseconds: u32) -> i32;
        fn ContinueDebugEvent(pid: u32, thread: u32, status: u32) -> i32;
    }

    pub struct Held(mpsc::Sender<()>, Option<thread::JoinHandle<()>>);

    impl Held {
        pub fn new(pid: u32) -> Held {
            let (release, released) = mpsc::channel();
            let (ready, is_ready) = mpsc::channel();
            let thread = thread::spawn(move || {
                // Answers what comes until nothing does for so long, or the process is gone.
                let answer = |quiet: u32| {
                    let mut event = [0u64; 32];
                    // SAFETY: room for more than a DEBUG_EVENT (176 bytes), by the thread that debugs.
                    while unsafe { WaitForDebugEvent(event.as_mut_ptr(), quiet) } != 0 {
                        let (code, pid, thread) = (event[0] as u32, (event[0] >> 32) as u32, event[1] as u32);
                        // SAFETY: as above.
                        unsafe { ContinueDebugEvent(pid, thread, 0x0001_0002) };
                        if code == 5 {
                            break;
                        }
                    }
                };
                // SAFETY: a process the test started.
                let debugs = unsafe { DebugActiveProcess(pid) != 0 && DebugSetProcessKillOnExit(0) != 0 };
                if debugs {
                    answer(500);
                }
                let _ = ready.send(debugs);
                let _ = released.recv();
                answer(2000);
            });
            assert!(is_ready.recv().unwrap(), "the process could not be debugged");
            Held(release, Some(thread))
        }

        /// Waits until it has ended, and is still there.
        pub fn ended(&self, process: &impl AsRawHandle) {
            let since = Instant::now();
            while super::left(process).is_none() {
                assert!(since.elapsed() < Duration::from_secs(10));
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            let _ = self.0.send(());
            if let Some(thread) = self.1.take() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_is_stuck_only_once_it_has_been_ending_for_long() {
        let exit = ExitStatus::default();
        let (began, second) = (Instant::now(), Duration::from_secs(1));
        let mut leaves = Leaves::default();
        assert!(leaves.stuck(7, None, began).is_none());
        // (From when it ended, not from when it was begun.)
        let ended = began + 100 * LET_GO_WITHIN;
        assert!(leaves.stuck(7, Some(exit), ended).is_none());
        assert!(leaves.stuck(7, Some(exit), ended + LET_GO_WITHIN - second).is_none());
        assert_eq!(leaves.stuck(7, Some(exit), ended + LET_GO_WITHIN), Some(exit));
        assert!(leaves.stuck(8, Some(exit), ended + LET_GO_WITHIN).is_none(), "another one has its own time");
        assert!(leaves.stuck(8, None, ended + LET_GO_WITHIN).is_none());
        assert!(leaves.stuck(8, Some(exit), ended + 2 * LET_GO_WITHIN).is_none(), "its time began anew");
    }

    #[test]
    fn what_ended_and_is_still_there_is_not_called_running() {
        assert!(allowed(false, || false).is_ok());
        assert_eq!(allowed(false, || true).unwrap_err().to_string(), LEAVING);
        assert_eq!(allowed(true, || false).unwrap_err().to_string(), RUNNING);
        assert_eq!(allowed(true, || true).unwrap_err().to_string(), RUNNING, "that one can be closed");
    }

    fn installed() -> (tempfile::TempDir, Config) {
        let temp = tempfile::tempdir().unwrap();
        for name in SHIPPED {
            let path = temp.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"shipped").unwrap();
        }
        let mut config = Config::default();
        config.paths.larp_exe = temp.path().join("tequila.exe");
        config.paths.cache_dir = temp.path().join("cache");
        (temp, config)
    }

    #[test]
    fn the_controller_menu_chord_is_passed_only_when_switched_on_and_survives_the_file() {
        let base = tempfile::tempdir().unwrap();
        let mut config = Config::initial(base.path());
        let chord = |config: &Config| {
            environment(config, base.path(), None).into_iter().find(|(name, _)| *name == "LARP_PAD_MENU_CHORD").map(|(_, to)| to)
        };
        assert!(!config.launch.pad_menu && config.launch.pad_menu_chord.is_empty());
        assert_eq!(chord(&config), None);
        config.launch.pad_menu_chord = "rb + lb".into();
        assert_eq!(chord(&config), None, "switched off");
        config.launch.pad_menu = true;
        assert_eq!(chord(&config).as_deref(), Some("LB+RB"));
        config.launch.pad_menu_chord = String::new();
        assert_eq!(chord(&config), None, "no buttons");

        config.launch.pad_menu_chord = "View+Menu".into();
        let saved = serde_json::to_vec(&config).unwrap();
        let text = String::from_utf8(saved.clone()).unwrap();
        assert!(text.contains(r#""padMenu":true"#) && text.contains(r#""padMenuChord":"View+Menu""#));
        assert_eq!(Config::parse_saved(&saved).unwrap().launch, config.launch);
        let old = Config::parse_saved(br#"{"launch":{}}"#).unwrap();
        assert!(!old.launch.pad_menu && old.launch.pad_menu_chord.is_empty());

        assert_eq!(crate::config::pad_chord("a+RT+lt").as_deref(), Some("A+LT+RT"));
        assert_eq!(crate::config::pad_chord("LB+nope"), None);
        config.launch.pad_menu_chord = "LB+nope".into();
        assert!(config.validate().is_err());
        assert!(config.repair_values());
        assert!(config.launch.pad_menu_chord.is_empty());
    }

    #[test]
    fn the_program_is_known_by_its_place() {
        let (temp, _config) = installed();
        assert!(is_program(&temp.path().join(r"native").join("tequila.exe")));
        assert!(is_program(&temp.path().join("Native").join("Tequila.exe")) || !cfg!(windows));
        assert!(!is_program(&temp.path().join("tequila.exe")));
        assert!(!is_program(&temp.path().join("native").join("tequila-native.exe")));
        // Any other folder of that name.
        let other = tempfile::tempdir().unwrap();
        fs::create_dir(other.path().join("native")).unwrap();
        assert!(!is_program(&other.path().join("native").join("tequila.exe")));
    }

    #[test]
    fn helpers_are_told_from_games_by_their_first_argument() {
        for line in [
            r#""C:\My Games\tequila.exe" native-later a b"#,
            r"C:\Games\tequila.exe native-prepare x",
            r#""C:\Games\tequila.exe"  "native-make" "D:\native game\x.exe""#,
        ] {
            assert!(is_helper(line), "{line}");
        }
        for line in [
            r#""C:\Games\tequila.exe" run "C:\native-games\game_scarlett_master.exe" --execute"#,
            r"C:\native-x\tequila.exe",
            r#""C:\native-x\tequila.exe""#,
            "",
        ] {
            assert!(!is_helper(line), "{line}");
        }
    }

    fn cleaning_leaves_the_release_and_everything_else() {
        let (temp, config) = installed();
        let native = temp.path().join("native");
        for name in MADE {
            fs::write(native.join(name), b"0123456789").unwrap();
        }
        fs::write(native.join("render.pack.77.part"), b"half").unwrap();
        fs::write(native.join("of-the-player.txt"), b"keep").unwrap();
        fs::create_dir_all(native.join("making/render.pack-1-b9")).unwrap();
        fs::write(native.join("making/render.pack-1-b9/0"), b"0123").unwrap();
        let cache = temp.path().join("cache/pipelines");
        fs::create_dir_all(cache.join("pc")).unwrap();
        fs::write(cache.join("pc/created.bin"), b"pipe").unwrap();
        fs::write(cache.join("classic.bin"), b"keep").unwrap();

        let before = state(&config).unwrap();
        assert!(before.missing.is_empty() && before.made);
        assert_eq!((before.made_bytes, before.pipeline_bytes), (78, 4));
        // (A start writes its programs again after an update.)
        assert_eq!(before.needed_bytes, SPARE + PROGRAMS_ROOM);
        assert_eq!(clean_unless(&config, false).unwrap(), 82);
        for name in SHIPPED {
            assert!(temp.path().join(name).is_file(), "{name}");
        }
        assert!(native.join("of-the-player.txt").is_file() && cache.join("classic.bin").is_file());
        assert_eq!(fs::read_dir(&native).unwrap().count(), 4);

        let after = state(&config).unwrap();
        assert!(!after.made && after.made_bytes == 0 && after.pipeline_bytes == 0);
        // One disk holds both here.
        assert_eq!(after.needed_bytes, PACK_ROOM + PIPELINE_ROOM + SPARE);
        let small = State { free_bytes: Some(9), needed_bytes: 5, cache_free_bytes: Some(1), cache_needed_bytes: 2, ..State::default() };
        assert_eq!(small.lacks_room(), Some((1, 2)));
        assert_eq!(State { cache_free_bytes: Some(2), ..small }.lacks_room(), None);
        fs::remove_file(native.join("tequila_native.dll")).unwrap();
        assert_eq!(state(&config).unwrap().missing, ["native/tequila_native.dll"]);
        assert_eq!(clean_unless(&config, false).unwrap(), 0);
    }

    #[test]
    fn the_program_says_which_build_it_was_made_from() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("tequila.exe");
        // A header, two sections and what `native/` writes at the beginning of its own.
        let mut file = vec![0u8; 0x400];
        file[..2].copy_from_slice(b"MZ");
        file[0x3c] = 0x80;
        file[0x80..0x84].copy_from_slice(b"PE\0\0");
        (file[0x86], file[0x94]) = (2, 0xf0);
        let sections = 0x80 + 24 + 0xf0;
        file[sections..sections + 6].copy_from_slice(b".text\0");
        file[sections + 40..sections + 48].copy_from_slice(b".pcdata\0");
        file[sections + 60..sections + 64].copy_from_slice(&0x300u32.to_le_bytes());
        file[0x300..0x308].copy_from_slice(b"HUSTLER2");
        for (i, byte) in file[0x308..0x328].iter_mut().enumerate() {
            *byte = u8::from_str_radix(&BUILD[i * 2..i * 2 + 2], 16).unwrap();
        }
        fs::write(&path, &file).unwrap();
        assert!(is_made_from(&path, BUILD));
        file[0x327] ^= 1;
        fs::write(&path, &file).unwrap();
        assert!(!is_made_from(&path, BUILD), "another build");
        fs::write(&path, &file[..0x310]).unwrap();
        assert!(!is_made_from(&path, BUILD), "cut short");
        assert!(!is_made_from(&std::env::current_exe().unwrap(), BUILD) && !is_made_from(&temp.path().join("none"), BUILD));
    }

    /// The names and numbers `tequila.exe` and the native program have, where this checkout has their sources.
    #[test]
    fn what_the_starter_says_is_what_the_launcher_expects() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let has = |file: &str, texts: &[&str]| {
            let Ok(source) = fs::read_to_string(repo.join(file)) else { return };
            for text in texts {
                assert!(source.contains(text), "{file}: {text}");
            }
        };
        has("apps/larp/src/native.rs", &[NOT_USED, &format!("\"{BUILD}\""), "SPARE: u64 = 4 << 30", "PROGRAMS: u64 = 512 << 20"]);
        has("apps/larp/src/native/making.rs", &["file: \"render.pack\"", "room: 3 << 30"]);
        has("apps/larp/src/native/prepare.rs", &["ROOM: u64 = 3 << 30", LATER_LOCK, LATER_STOP]);
        has("native/crates/tequila-pc/src/system/program.rs", &["*b\"HUSTLER2\"", "b\".pcdata\\0\"", LIBRARY]);
        has("native/crates/tequila-pc/src/system/ending.rs", &["ASIDE: Duration = Duration::from_secs(1)", "SAVES: Duration = Duration::from_secs(8)"]);
    }

    #[test]
    fn fast_startup_is_independent_of_intro_movies() {
        let logs = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.paths.data_dir = logs.path().into();
        config.launch = serde_json::from_str(r#"{"skipIntro":false}"#).unwrap();
        assert!(config.launch.fast_startup);
        let vars = environment(&config, logs.path(), None);
        assert!(!vars.iter().any(|(key, _)| matches!(*key, "LARP_SKIP_INTRO" | "LARP_FAST_STARTUP")));
        config.launch = serde_json::from_str(r#"{"skipIntro":true,"fastStartup":false}"#).unwrap();
        let vars = environment(&config, logs.path(), None);
        assert!(vars.contains(&("LARP_SKIP_INTRO", "on".into())));
        assert!(vars.contains(&("LARP_FAST_STARTUP", "0".into())));
        assert_eq!(serde_json::to_value(&config.launch).unwrap()["fastStartup"], false);
    }

    #[test]
    fn a_native_start_is_given_what_the_classic_one_gets_as_arguments() {
        let mut config = Config::default();
        config.launch.console = "series-x".into();
        config.launch.card_budget = Some(6000);
        let logs = tempfile::tempdir().unwrap();
        config.paths.data_dir = logs.path().into();
        let skips = |config: &Config| environment(config, logs.path(), None).iter().any(|(name, _)| *name == "LARP_SKIP_INTRO");
        assert!(skips(&config));
        fs::create_dir(logs.path().join("7952987A")).unwrap();
        fs::write(logs.path().join("7952987A/settings.ini"), "skip_intro = all\n").unwrap();
        assert!(!skips(&config));
        fs::write(logs.path().join("7952987A/settings.ini"), "skip_intro = off\n").unwrap();
        assert!(skips(&config));
        config.launch.skip_intro = false;
        assert!(!skips(&config));
        let set = environment(&config, logs.path(), None);
        assert!(set.contains(&("LARP_CONSOLE", "series-x".into())));
        assert!(set.contains(&("LARP_CARD_BUDGET_MB", "6000".into())));
        assert!(!set.iter().any(|(name, _)| *name == "LARP_STREAM_BUDGET_MB"));
        assert!(set.iter().any(|(name, to)| *name == "LARP_LOG_FILE" && Path::new(to).is_absolute()));
        assert!(!set.iter().any(|(name, _)| matches!(*name, "LARP_RDNA2_BENT_CONES" | "LARP_RDNA2_NIGHT_SHADOWS")));
        config.launch.rdna2_shadow_fix = false;
        let set_off = environment(&config, logs.path(), None);
        assert!(set_off.contains(&("LARP_RDNA2_BENT_CONES", "0".into())));
        assert!(set_off.contains(&("LARP_RDNA2_NIGHT_SHADOWS", "0".into())));
        config.launch.rdna2_shadow_fix = true;
        // A log the player asked for stays.
        let set = environment(&config, logs.path(), Some("D:/x.log".into()));
        assert!(!set.iter().any(|(name, _)| *name == "LARP_LOG_FILE"));
    }

    #[test]
    fn old_native_logs_are_not_taken_for_the_new_games() {
        let temp = tempfile::tempdir().unwrap();
        let log = log_beside(&temp.path().join(START_LOG));
        assert_eq!(log.file_name().unwrap(), "tequila-native.log");
        for (name, text) in [("tequila-native.log", "one"), ("tequila-native-pipelines.log", "p"), ("tequila.log", "t"), ("launcher.log", "l")] {
            fs::write(temp.path().join(name), text).unwrap();
        }
        let again = temp.path().join("tequila-native-again2.log");
        fs::write(&again, "two").unwrap();
        let later = std::time::SystemTime::now() + Duration::from_secs(5);
        fs::File::options().write(true).open(&again).unwrap().set_modified(later).unwrap();
        assert_eq!(current_log(&log), again);
        assert_eq!(logs(&log).len(), 3);
        put_logs_away(&log);
        assert!(!log.exists() && !again.exists());
        assert_eq!(fs::read_to_string(temp.path().join("tequila-native-previous.log")).unwrap(), "two");
        assert_eq!(current_log(&log), log);
        assert!(temp.path().join("tequila-native-pipelines.log").is_file() && temp.path().join("launcher.log").is_file());
    }

    /// (One test, as each of its parts asks for any native game of this PC. A real one may be running beside it: then
    /// what asks for any is left out.) Windows' own command prompt stands in for the game's program: it is found by where
    /// it lies.
    #[cfg(windows)]
    #[test]
    fn a_running_game_is_found_kept_from_cleaning_and_followed_to_its_end() {
        let (temp, config) = installed();
        let native = temp.path().join("native");
        fs::write(native.join(PACK), b"0123456789").unwrap();
        let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe");
        fs::copy(&shell, native.join(PROGRAM)).unwrap();
        let start = |at: &Path, args: &[&str]| {
            crate::process::command(at).args(args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        assert!(game(Some(&native)).is_none());
        let real = running();
        let mut child = start(&native.join(PROGRAM), &["/k"]);
        let found = game(Some(&native)).unwrap();
        assert_eq!(found.pid, child.id());
        assert!(running() && state(&config).unwrap().running);
        assert!(game(Some(&temp.path().join("other"))).is_none());
        assert_eq!(clean(&config).unwrap_err().to_string(), RUNNING);
        assert!(native.join(PACK).is_file());
        // It is what Discord's presence takes, with the program itself as the game's image.
        if !real {
            assert_eq!(crate::game_state::sample(None, None).unwrap().pid, child.id());
        }
        // It was not made from the game of that build, so nothing is read out of it.
        assert!(!is_of_known_build(child.id()));
        // Stop ends what `tequila.exe` has started, but for the game: that is to save first.
        assert!(!helpers_of(std::process::id()).iter().any(|helper| helper.pid == child.id()));
        found.stop().unwrap();
        child.wait().unwrap();
        assert!(found.ended().unwrap().is_some());
        assert!(game(Some(&native)).is_none());

        // The same program started by a helper of `tequila.exe` compiles pipelines: no game.
        let starter = temp.path().join("tequila.exe");
        fs::copy(&shell, &starter).unwrap();
        let program = native.join(PROGRAM);
        let mut helper = {
            use std::os::windows::process::CommandExt;
            let mut command = crate::process::command(&starter);
            command.raw_arg(format!(r#"native-later /d /k ""{}" /k""#, program.display()));
            command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        let began = Instant::now();
        while helpers_of(helper.id()).is_empty() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let family = helpers_of(helper.id());
        assert_eq!(family.len(), 1);
        assert!(is_native_process(family[0].pid) && is_helper_process(helper.id()));
        assert!(at_work(&native) && !at_work(&temp.path().join("other/native")));
        assert!(game(Some(&native)).is_none() && (real || !running()));
        assert!(crate::game_state::sample(None, None).is_none_or(|s| s.pid != helper.id() && s.pid != family[0].pid));
        for process in &family {
            process.stop().unwrap();
        }
        helper.kill().unwrap();
        helper.wait().unwrap();

        // (Windows lets go of a program's file a moment after its end.)
        let began = Instant::now();
        while clean_unless(&config, false).is_err() && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!native.join(PACK).exists() && !native.join(PROGRAM).exists());
        cleaning_leaves_the_release_and_everything_else();
    }

    #[cfg(windows)]
    #[test]
    fn work_behind_the_last_game_is_asked_to_stop() {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir().unwrap();
        stop_later(temp.path()).unwrap();
        let held = fs::File::options().write(true).create(true).truncate(true).share_mode(0).open(temp.path().join(LATER_LOCK)).unwrap();
        let stop = temp.path().join(LATER_STOP);
        let asked = stop.clone();
        let other = std::thread::spawn(move || {
            while !asked.exists() {
                std::thread::sleep(Duration::from_millis(10));
            }
            drop(held);
        });
        stop_later(temp.path()).unwrap();
        other.join().unwrap();
        assert!(!stop.exists());
    }
}
