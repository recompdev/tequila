//! Memory the process does not touch goes back to Windows when the PC runs short of it (`docs/PC_SYSTEM.md`, "Memory goes back"). From Darner's `ramtrim.rs`.
//!
//! Pages only leave the process's working set. What is in them stays: a page of a file is read again from there, one the process wrote comes
//! back from where Windows put it. What Windows has promised (the commit) does not get less.
//!
//! The driver holds a lock while it reads its files of programs, and pages that have to come back meanwhile have stopped a start in Darner. So nothing is
//! done while a pipeline is wanted or the driver's own threads work, nor for a while after ([`Why::quiet`], [`FILES_QUIET`]).
use std::collections::HashMap;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::ProcessStatus::{K32EmptyWorkingSet, K32GetMappedFileNameW, K32GetProcessMemoryInfo, K32QueryWorkingSetEx, PROCESS_MEMORY_COUNTERS, PSAPI_WORKING_SET_EX_INFORMATION};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_MAPPED, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_GUARD, PAGE_NOCACHE, PAGE_READONLY, PAGE_WRITECOMBINE, VirtualQuery, VirtualUnlock,
};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;
const PAGE: usize = 4096;
/// Windows gives no lower address. (The game's own memory lies below 1 TiB ([`super::memory`]), but so may the driver's files: the game's program knows no
/// high addresses, so Windows puts what the driver maps among the lowest there are. On one PC (Windows 11, driver 621.47) they were at 4 and 75 GiB, and while
/// only what lies above 1 TiB was looked at, nothing ever went back. What is of the game's has no file's name, or the name of one that is only read.)
const FROM: usize = 1 << 16;

/// What goes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Mode {
    Off = 0,
    /// What the graphics driver has mapped of its files with programs, when memory is short.
    Driver = 1,
    /// Those, and other files that are only read; also when the process has very much.
    Files = 2,
    /// Everything at once. (The next frames are long: the game wants much of it again.)
    Whole = 3,
}

impl Mode {
    /// By its name in Darner's menu.
    pub(crate) fn named(name: &str) -> Option<Mode> {
        Some(match name {
            "driver-cache" => Mode::Driver,
            "soft" => Mode::Files,
            "whole" => Mode::Whole,
            "off" | "0" => Mode::Off,
            _ => return None,
        })
    }
}

static MODE: AtomicU8 = AtomicU8::new(0);
/// Bytes that went back since the start.
static WENT: AtomicU64 = AtomicU64::new(0);
/// Somebody has very little memory left ([`pressed`]).
static PRESSED: AtomicBool = AtomicBool::new(false);

/// Memory gets so short that pipelines may have to go, each of which costs a frame when it is wanted again. What the driver has mapped of its files is
/// gigabytes that nobody misses, and our own pack and list of pipelines are read once: that goes back as soon as nothing was compiled for
/// [`PRESSED_QUIET`]. (Nothing where the player has this off.)
pub(crate) fn pressed() {
    PRESSED.store(true, Relaxed);
}

const PRESSED_QUIET: Duration = Duration::from_secs(2);

/// Counts at once.
pub(crate) fn set(mode: Mode) {
    static THREAD: Once = Once::new();
    MODE.store(mode as u8, Relaxed);
    if mode != Mode::Off {
        THREAD.call_once(|| {
            if let Err(e) = std::thread::Builder::new().name("pc-trim".into()).spawn(work) {
                tracing::warn!("system: no memory goes back to Windows: {e}");
            }
        });
    }
}

fn mode() -> Mode {
    [Mode::Off, Mode::Driver, Mode::Files, Mode::Whole][usize::from(MODE.load(Relaxed)).min(3)]
}

/// Whether working-set trimming is enabled (`ram_trim != off`).
pub(crate) fn enabled() -> bool {
    mode() != Mode::Off
}

fn may_trim_drivers(world: bool, mode: Mode) -> bool {
    !world && mode != Mode::Off
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    /// The PC has little memory left.
    Short,
    /// The process has very much of it.
    Large,
}

impl Why {
    /// So long nothing was compiled.
    fn quiet(self) -> Duration {
        Duration::from_secs(if self == Why::Short { 10 } else { 60 })
    }
}

/// The driver's own files are left alone for so long after something was compiled.
const FILES_QUIET: Duration = Duration::from_secs(60);

/// Whether something is to go back. `on`: it was so the last time, and goes on until there is some more room.
fn wanted(mode: Mode, total: u64, free: u64, has: u64, on: bool) -> Option<Why> {
    let short = (total / 10).clamp(3 * GIB, 8 * GIB) + if on { GIB } else { 0 };
    let large = (total / 5 * 2).clamp(6 * GIB, 20 * GIB);
    let large = if on { large - large / 8 } else { large };
    if mode == Mode::Off {
        None
    } else if free < short {
        Some(Why::Short)
    } else {
        (mode != Mode::Driver && has >= large).then_some(Why::Large)
    }
}

/// How long to wait after everything went back, which gave `gave` bytes.
fn rest(why: Why, gave: u64) -> Duration {
    Duration::from_secs(if why == Why::Short && gave >= 512 * MIB { 30 } else { 120 })
}

/// Of the driver's files with programs.
fn of_the_driver(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".nvph") || [r"\nvidia\dxcache\", r"\nvidia\glcache\", r"\amd\dxcache\", r"\amd\dxccache\", r"\d3dscache\"].iter().any(|folder| name.contains(folder))
}

/// Pages that are there, not held (`VirtualLock`) and not large ones, as (first, how many).
fn runs(flags: impl Iterator<Item = usize>) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for (i, _) in flags.enumerate().filter(|(_, f)| f & (1 | 1 << 22 | 1 << 23) == 1) {
        match runs.last_mut() {
            Some((first, n)) if *first + *n == i => *n += 1,
            _ => runs.push((i, 1)),
        }
    }
    runs
}

/// Takes the pages of these bytes out of the working set. How many bytes were there.
fn take(at: usize, bytes: usize) -> u64 {
    let mut taken = 0;
    let (mut page, end) = (at / PAGE, (at + bytes).div_ceil(PAGE));
    while page < end {
        let n = (end - page).min(1024);
        let ask = |i: usize| PSAPI_WORKING_SET_EX_INFORMATION { VirtualAddress: ((page + i) * PAGE) as *mut _, ..Default::default() };
        let mut said: Vec<_> = (0..n).map(ask).collect();
        // SAFETY: a question about this process, with room for the answers; it does not touch the pages.
        let known = unsafe { K32QueryWorkingSetEx(HANDLE(GetCurrentProcess()), said.as_mut_ptr().cast(), size_of_val(&said[..]) as u32) }.as_bool();
        if known {
            // SAFETY: a number throughout.
            for (first, n) in runs(said.iter().map(|page| unsafe { page.VirtualAttributes.Flags })) {
                // SAFETY: of pages that are not held this takes them out of the working set, and says that they were not held. If they are gone
                // by now it only fails.
                unsafe { VirtualUnlock(((page + first) * PAGE) as *const _, n * PAGE) };
                taken += (n * PAGE) as u64;
            }
        }
        page += n;
    }
    taken
}

/// A stretch of a mapped file, and whether it is the driver's.
#[derive(Clone, Copy)]
struct Stretch {
    at: usize,
    bytes: usize,
    driver: bool,
}

/// The mapped files, those of the driver first.
fn files(all: bool) -> Vec<Stretch> {
    const SMALLEST: usize = 1 << 20;
    let mut names: HashMap<usize, Option<bool>> = HashMap::new();
    let (mut list, mut at, mut asked) = (Vec::new(), FROM, 0u32);
    // SAFETY: noughts are fine for it.
    let mut said: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a question about this process, with room for the answer.
    while unsafe { VirtualQuery(at as *const _, &mut said, size_of::<MEMORY_BASIC_INFORMATION>()) } != 0 {
        let (base, bytes) = (said.BaseAddress as usize, said.RegionSize);
        if said.State == MEM_COMMIT && said.Type == MEM_MAPPED {
            // (Without a name it is not a file's, and somebody wrote it.)
            let driver = *names.entry(said.AllocationBase as usize).or_insert_with(|| {
                let mut name = [0u16; 520];
                // SAFETY: as above.
                let n = unsafe { K32GetMappedFileNameW(HANDLE(GetCurrentProcess()), base as *const _, &mut name) } as usize;
                (n > 0).then(|| of_the_driver(&String::from_utf16_lossy(&name[..n.min(name.len())])))
            });
            let only_read = said.Protect & (PAGE_GUARD | PAGE_NOCACHE | PAGE_WRITECOMBINE) == 0 && matches!(said.Protect & 0xff, PAGE_READONLY | PAGE_EXECUTE_READ);
            match driver {
                Some(true) => list.push(Stretch { at: base, bytes, driver: true }),
                Some(false) if all && only_read && bytes >= SMALLEST => list.push(Stretch { at: base, bytes, driver: false }),
                _ => {}
            }
        }
        let Some(next) = base.checked_add(bytes.max(PAGE)) else { break };
        at = next;
        asked += 1;
        // (Each question takes a lock that others want as well.)
        if asked.is_multiple_of(64) {
            std::thread::yield_now();
        }
    }
    list.sort_by_key(|s| !s.driver);
    list
}

/// Takes all of the driver's files with programs out of this process' memory, at once. Nothing is lost: Windows keeps the pages for as long as nobody
/// else wants the room, and they are read again where the driver looks. How many bytes of them are open. (Only while no pipeline is being made: the driver
/// holds a lock while it reads.)
pub(crate) fn the_drivers() -> u64 {
    if !may_trim_drivers(crate::render::frames::world_drawn(), mode()) {
        return 0;
    }
    const PIECE: usize = 64 << 20;
    let mut open = 0;
    for s in files(false).iter().filter(|s| s.driver) {
        for at in (s.at..s.at + s.bytes).step_by(PIECE) {
            // SAFETY: of pages that are not held this takes them out of the working set, and says that they were not held. If they are gone by now it only
            // fails.
            unsafe { VirtualUnlock(at as *const _, PIECE.min(s.at + s.bytes - at)) };
            std::thread::sleep(Duration::from_millis(1));
        }
        open += s.bytes as u64;
    }
    open
}

/// The PC's memory and what is free of it.
fn memory() -> Option<(u64, u64)> {
    // SAFETY: a question with a structure that says how large it is.
    unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut all) != 0).then_some((all.ullTotalPhys, all.ullAvailPhys))
    }
}

/// What the process has in memory.
fn has() -> u64 {
    let mut said = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: as above.
    let known = unsafe { K32GetProcessMemoryInfo(HANDLE(GetCurrentProcess()), &mut said, said.cb) }.as_bool();
    if known { said.WorkingSetSize as u64 } else { 0 }
}

/// The thread's work: looks once a second, and gives a little back at a time.
fn work() {
    const LOOKS: Duration = Duration::from_secs(1);
    const AT_A_TIME: usize = 4 << 20;
    const BETWEEN: Duration = Duration::from_millis(16);
    /// The list of files is made anew after so long.
    const LISTED: Duration = Duration::from_secs(60);
    let (mut busy, mut on) = (Instant::now(), false);
    let mut listed: Option<Instant> = None;
    let mut list = Vec::new();
    let mut whole: Option<(Instant, Duration)> = None;
    let mut told = (Instant::now(), 0);
    // (Until so much was gone through once.)
    let mut pressed = false;
    loop {
        std::thread::sleep(LOOKS);
        let mode = mode();
        if crate::render::compiles() {
            busy = Instant::now();
        }
        let Some((total, free)) = memory() else { continue };
        let why = wanted(mode, total, free, has(), on);
        on = why.is_some();
        if PRESSED.swap(false, Relaxed) && on && !pressed {
            pressed = true;
            // (The driver may have looked at all of it since the list was gone through last.)
            listed = None;
        }
        pressed &= on;
        let Some(why) = why.filter(|why| busy.elapsed() >= if pressed { PRESSED_QUIET } else { why.quiet() }) else { continue };
        if mode == Mode::Whole {
            if whole.is_none_or(|(since, rest)| since.elapsed() >= rest) {
                let (before, began) = (has(), Instant::now());
                // SAFETY: this process; what is in its memory stays as it is.
                let done = unsafe { K32EmptyWorkingSet(HANDLE(GetCurrentProcess())) }.as_bool();
                let gave = before.saturating_sub(has());
                WENT.fetch_add(gave, Relaxed);
                whole = Some((Instant::now(), rest(why, gave)));
                tracing::info!("system: memory went back ({why:?}, {} MiB were free): {} of {} MiB in {:?}{}", free / MIB, gave / MIB, before / MIB, began.elapsed(), if done { "" } else { "; Windows would not" });
            }
            continue;
        }
        if listed.is_none_or(|since| since.elapsed() >= LISTED) {
            (listed, list) = (Some(Instant::now()), files(mode == Mode::Files || pressed));
            list.reverse();
        }
        let began = Instant::now();
        while began.elapsed() < LOOKS && !crate::render::compiles() {
            let Some(next) = list.last_mut() else { break };
            if next.driver && busy.elapsed() < if pressed { PRESSED_QUIET } else { FILES_QUIET } {
                break;
            }
            let bytes = next.bytes.min(AT_A_TIME);
            let taken = take(next.at, bytes);
            (next.at, next.bytes) = (next.at + bytes, next.bytes - bytes);
            if next.bytes == 0 {
                list.pop();
                pressed &= !list.is_empty();
            }
            WENT.fetch_add(taken, Relaxed);
            if taken > 0 {
                std::thread::sleep(BETWEEN);
            }
        }
        let went = WENT.load(Relaxed);
        if went > told.1 && (told.0.elapsed() >= Duration::from_secs(30) || (list.is_empty() && went - told.1 >= 256 * MIB)) {
            tracing::info!("system: memory went back ({why:?}, {} MiB were free): {} MiB of files, {} since the start", free / MIB, (went - told.1) / MIB, went / MIB);
            told = (Instant::now(), went);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_begins_at_a_line_and_goes_on_a_little() {
        let total = 32 * GIB;
        assert_eq!(wanted(Mode::Files, total, 3 * GIB, GIB, false), Some(Why::Short));
        assert_eq!(wanted(Mode::Files, total, 4 * GIB, GIB, false), None);
        assert_eq!(wanted(Mode::Files, total, 4 * GIB, GIB, true), Some(Why::Short));
        assert_eq!(wanted(Mode::Files, total, 9 * GIB, 13 * GIB, false), Some(Why::Large));
        assert_eq!((wanted(Mode::Driver, total, 9 * GIB, 13 * GIB, false), wanted(Mode::Off, total, 0, 30 * GIB, true)), (None, None));
    }

    #[test]
    fn only_pages_that_are_there_and_nobody_holds_go() {
        assert_eq!(runs([1, 1, 0, 1 | 1 << 22, 1, 1 | 1 << 23, 1, 1].into_iter()), [(0, 2), (4, 1), (6, 2)]);
        assert!(of_the_driver(r"\Device\HarddiskVolume3\Users\a\AppData\Local\NVIDIA\DXCache\12ab.nvph") && !of_the_driver(r"\Device\HarddiskVolume3\a\render.pack"));
        assert_eq!(["driver-cache", "soft", "whole", "off", "what"].map(Mode::named), [Some(Mode::Driver), Some(Mode::Files), Some(Mode::Whole), Some(Mode::Off), None]);
    }

    #[test]
    fn driver_cache_trim_skips_in_world_and_when_off() {
        assert!(!may_trim_drivers(false, Mode::Off));
        assert!(!may_trim_drivers(true, Mode::Driver));
        assert!(!may_trim_drivers(true, Mode::Files));
        assert!(!may_trim_drivers(true, Mode::Whole));
        assert!(may_trim_drivers(false, Mode::Driver));
        assert!(may_trim_drivers(false, Mode::Files));
        assert!(may_trim_drivers(false, Mode::Whole));
    }

    #[test]
    fn what_goes_back_is_the_same_when_it_is_read_again() {
        let bytes: Vec<u8> = (0..1usize << 20).map(|i| (i * 7 + i / 4096) as u8).collect();
        let copy = bytes.clone();
        assert!(take(bytes.as_ptr() as usize, bytes.len()) >= bytes.len() as u64 / 2);
        assert_eq!(bytes, copy);
    }
}
