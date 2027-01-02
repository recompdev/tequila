//! Which of the PC's processors the game's threads run on, and which of them go first.
//!
//! The engine lays its threads out for fourteen equal processors. A PC may have two kinds, and one of the slower ones is no place for a thread a frame
//! waits for. So where the faster kind has fourteen processors or more, all of the game's threads stay on it, and Windows spreads them there. Of an
//! AMD with two halves it is the half with the larger cache, or the first. Pipelines made ahead while one plays go to the others. Where the halves have
//! twelve processors each (7900X, 7900X3D), the renderer's own threads go to the others too, as in Tequila. A half with a larger cache than the other
//! holds the game from eight processors on (7950X3D with SMT off). Where nothing is bound, the threads had better stay off slow cores that are away
//! from the large cache (Intel's Core Ultra).
//!
//! - `LARP_CORES`, on what Tequila's names stand for here:
//!   - `auto` or `ccd`: the above. Smaller cache groups (e.g. four cores on Zen 2) stay together. `fast`: the same without the second half of an AMD, which stays idle.
//!   - `split` (AMD with two halves): the engine's threads on one half, even one of twelve processors, and the renderer's own, with the work that can wait,
//!     on the other.
//!   - `no-lpe` (Intel): as `fast`, and off the slow cores that are away from the large cache.
//!   - `primary`: one processor of each core.
//!   - `title`: each of the console's fourteen processors is a core here, and threads go where the engine puts them. (Not with fewer than fourteen cores.)
//!   - `free`: nothing is bound.
//! - `LARP_AUDIO_CORES`: the threads that decode the sound are where the renderer's are (`fast`), there but on one processor of each core (`primary`), or
//!   anywhere (`all`).
//! - `LARP_BG_ECORES`: `0` leaves the work nobody waits for anywhere, `1` moves it even with `LARP_CORES=free`.
//! - `LARP_JOB_CORES=all`: the engine's workers may use the slower ones too.
//! - `LARP_PC_PLACEMENT_OPT` (Intel hybrid, auto mode): with SMT, prefer the recording pool for main and queue threads where the game is unbound.
//!   `0` restores the old placement. `1` also experiments with distinct ideal processors for draw and recording threads, and where a hybrid is too
//!   small for a recording pool (6P+4E, 8P+8E without SMT) it prefers the faster cores for the main and queue threads.
//! - `LARP_DISABLE_ECOQOS=0`: the threads do not each ask for full speed (the program as a whole does, `system::threads`).
//! - `LARP_TITLE_PRIORITY_MAX`: how high a thread may stand (`off`: as high as it likes); 1 where there are twelve processors or fewer.
//!
//! The engine gives its workers more than its threads that draw, which on the console have processors of their own. Here workers push them aside in the
//! middle of a list. So those that draw stand highest, and the workers as everybody else. (`LARP_RECORD_SIDE=0`, "Render thread priority boost".)
//!
//! From Tequila (`crates/larp-hle/src/modules/placement.rs`, after larp-more-better and MiniXS, GPL-3.0-or-later).
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::SystemInformation::{
    GROUP_AFFINITY, GetLogicalProcessorInformationEx, LOGICAL_PROCESSOR_RELATIONSHIP, RelationCache, RelationProcessorCore,
};
use windows_sys::Win32::System::Threading::*;

/// Processors the console gives the game.
const CONSOLE_PROCESSORS: u32 = 14;

/// What `LARP_CORES` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Auto,
    Split,
    Fast,
    NoLpe,
    Primary,
    Title,
    Free,
}

/// `maker`: of the processor. (Others than AMD have no halves, others than Intel none of the slowest kind.)
fn mode(asked: Option<&str>, maker: &[u8]) -> Option<Mode> {
    let mode = match asked.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "auto" | "ccd" => Mode::Auto,
        "split" => Mode::Split,
        "fast" => Mode::Fast,
        "no-lpe" | "nolpe" | "no_lpe" => Mode::NoLpe,
        "primary" => Mode::Primary,
        "title" => Mode::Title,
        "free" => Mode::Free,
        _ => return None,
    };
    let there = match mode {
        Mode::Split => maker == b"AuthenticAMD",
        Mode::NoLpe => maker == b"GenuineIntel",
        _ => true,
    };
    Some(if there { mode } else { Mode::Fast })
}

/// Who made the processor, as it says itself.
fn maker() -> [u8; 12] {
    let said = std::arch::x86_64::__cpuid(0);
    let mut name = [0; 12];
    for (to, word) in name.as_chunks_mut::<4>().0.iter_mut().zip([said.ebx, said.edx, said.ecx]) {
        *to = word.to_le_bytes();
    }
    name
}

/// The engine's threads by where they begin: those that draw, those that record, its workers (and the sound's mixer, which asks for the highest).
const DRAWS: usize = 0x23C_EFB0;
const RECORDS: usize = 0x43C_4140;
const WORKS: usize = 0x221_C1F0;
/// The same for the journal, in this order.
pub(crate) const ROUTINES: [usize; 3] = [DRAWS, RECORDS, WORKS];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Placement {
    /// All of the game's threads.
    bound: Option<usize>,
    /// Where nothing is bound: preferred processors for drawing and recording.
    recording: Option<usize>,
    /// For work nobody waits for.
    behind: Option<usize>,
    /// The latter are slower ones beside the same cache.
    slower: bool,
    /// The renderer's own threads, where they have others than the engine's.
    ours: Option<usize>,
    /// Where nothing is bound: what all of them had better use.
    better: Option<usize>,
    /// Extra preference for the main thread and the threads retiring fences and resetting lists.
    front: Option<usize>,
    /// One logical processor per fast physical core for Windows' ideal processor hints. Zero disables the hints.
    ideals: usize,
}

/// `cores`: of each its class (the higher the faster) and its processors; `caches`: of each of the third level its size and its processors.
fn select(cores: &[(u8, u64)], caches: &[(u64, u64)], allowed: u64, mode: Mode) -> Placement {
    let Some(fastest) = cores.iter().map(|c| c.0).max() else { return Placement::default() };
    let known = cores.iter().fold(0, |all, c| all | c.1);
    let fast = cores.iter().filter(|c| c.0 == fastest).fold(0, |all, c| all | c.1);
    let mut over: Vec<(u64, u64)> = caches.iter().filter(|c| c.0 != 0 && c.1 & fast != 0).copied().collect();
    let shared = over.iter().fold(0, |all, c| all | c.1 & known);
    let largest = over.iter().map(|c| c.0).max().unwrap_or(0);
    let uneven = known & !fast == 0 && over.iter().any(|c| c.0 < largest);
    over.retain(|c| c.0 == largest);
    over.sort_unstable_by_key(|c| c.1.trailing_zeros());
    // One large enough by itself, of several alike; else all of them.
    let enough = |mask: u64| mask.count_ones() >= CONSOLE_PROCESSORS;
    let one = over.iter().map(|c| c.1 & fast).find(|&mask| enough(mask & allowed));
    // A 3700X reports two four-core L3 groups. Splitting those leaves just eight logical processors for the engine's fourteen.
    // Keep automatic splits for the twelve-processor groups of a 7900X and 7900X3D. LARP_CORES=split still forces the old choice.
    let halved = mode == Mode::Split || mode == Mode::Auto && one.is_none() && over.first().is_some_and(|c| (c.1 & fast & allowed).count_ones() >= 12);
    let whole = match over.first() {
        Some(first) if halved && one.is_none() && (fast & allowed & !first.1).count_ones() >= 8 && known & !fast == 0 => first.1 & fast,
        _ => one.unwrap_or_else(|| over.iter().fold(0, |all, c| all | c.1 & fast)),
    };
    let better = if whole & allowed != 0 { whole & allowed } else { fast & allowed };
    // The one group with the larger cache (V-Cache) is worth holding to with fewer processors than the console has.
    let cached = uneven && over.len() == 1 && (over[0].1 & fast & allowed).count_ones() >= 8;
    let rest = fast & allowed & !better;
    if halved && rest.count_ones() >= 8 && known & !fast == 0 && (better == whole || enough(better)) {
        return Placement { bound: Some(better as usize), ours: Some(rest as usize), behind: Some(rest as usize), ..Default::default() };
    }
    let bound = match mode {
        Mode::Title | Mode::Free => None,
        // One processor of each core.
        Mode::Primary => {
            let ones = cores.iter().map(|c| c.1 & better).fold(0, |all, c| all | c & c.wrapping_neg());
            [ones, better].into_iter().find(|&m| m != 0 && m != allowed).map(|m| m as usize)
        }
        _ => (better != allowed && (enough(better) || cached)).then_some(better as usize),
    };
    // The other half of such an AMD, or the slower ones beside the same cache.
    let halves = mode == Mode::Auto && bound.is_some() && rest.count_ones() >= 8 && known & !fast == 0;
    let slow = allowed & shared & !fast;
    let slower = slow.count_ones() >= 4 && (allowed & fast).count_ones() >= 4;
    let behind = if halves { Some(rest as usize) } else { slower.then_some(slow as usize) };
    // (The desktops with twenty processors, whose faster ones are too few for all of the game's threads.)
    let whole = cores.iter().filter(|c| c.0 == fastest && c.1 & allowed != 0).count();
    let many = fast & allowed == fast && fast.count_ones() >= 8 && whole >= 6 && slow.count_ones() >= 8 && (fast | slow).count_ones() >= 20;
    let ahead = matches!(mode, Mode::Auto | Mode::Split | Mode::Fast);
    let recording = (ahead && bound.is_none() && slower && many).then_some(fast as usize);
    // Slow ones beside the large cache, and slower ones away from it.
    let near = shared & allowed;
    let away = matches!(mode, Mode::Auto | Mode::NoLpe) && bound.is_none() && slow != 0 && near != allowed && enough(near);
    Placement { bound, recording, behind, slower, better: away.then_some(near as usize), ..Default::default() }
}

/// On six P-core hybrids the whole game cannot fit. Prefer the recording pool for the main and queue threads,
/// leaving general workers free to use E-cores. Individual ideal processors spread recording bursts across more
/// physical cores but can increase adjacent timing deltas, so keep them opt-in even on larger hybrids.
/// `cores`: only the processors the program may use.
fn frame_placement(mut at: Placement, cores: &[(u8, u64)], mode: Mode, maker: &[u8], opt: Option<&str>) -> Placement {
    if mode != Mode::Auto || maker != b"GenuineIntel" || !at.slower || off(opt) {
        return at;
    }
    // Too small for a recording pool: only on request, and only the main and queue preference.
    if at.bound.is_none() && at.recording.is_none() && opt.map(str::trim) == Some("1") {
        let fastest = cores.iter().map(|c| c.0).max();
        at.front = fastest.map(|class| cores.iter().filter(|c| c.0 == class).fold(0, |all, c| all | c.1 as usize));
        return at;
    }
    let fast = at.bound.or(at.recording).unwrap_or(0);
    let ones = cores.iter().map(|c| c.1 as usize & fast).fold(0, |all, c| all | c & c.wrapping_neg());
    if ones != fast {
        at.front = at.recording;
        if opt.map(str::trim) == Some("1") {
            at.ideals = ones;
        }
    }
    at
}

/// The first core for drawing, then one per recording worker. Surplus workers have no individual hint.
fn ideal(mut mask: usize, index: u32) -> Option<u32> {
    if index >= mask.count_ones() {
        return None;
    }
    for _ in 0..index {
        mask &= mask - 1;
    }
    Some(mask.trailing_zeros())
}

/// For each of the console's processors a core of the PC's faster kind, in the PC's order. `None`: it has fewer.
fn cores_for_each(cores: &[(u8, u64)]) -> Option<[u64; CONSOLE_PROCESSORS as usize]> {
    let fastest = cores.iter().map(|c| c.0).max()?;
    let mut fast: Vec<u64> = cores.iter().filter(|c| c.0 == fastest && c.1 != 0).map(|c| c.1).collect();
    fast.sort_unstable_by_key(|c| c.trailing_zeros());
    fast.first_chunk().copied()
}

/// Where a thread goes that the engine puts on these of the console's processors (`LARP_CORES=title`). `None`: nowhere in particular.
pub(crate) fn of_the_console(wish: usize) -> Option<usize> {
    static CORES: OnceLock<Option<[u64; CONSOLE_PROCESSORS as usize]>> = OnceLock::new();
    let cores = CORES.get_or_init(|| {
        if asked() != Mode::Title {
            return None;
        }
        let cores = cores_for_each(&topology().0);
        match &cores {
            Some(c) => tracing::info!("threads: the console's processors are these: {}", c.iter().map(|&c| listed(Some(c as usize))).collect::<Vec<_>>().join(", ")),
            None => tracing::warn!("threads: LARP_CORES=title needs {CONSOLE_PROCESSORS} cores of the faster kind; the threads run anywhere"),
        }
        cores
    });
    translated(wish, cores.as_ref()?)
}

/// (The engine's "all of them" comes from the PC's own number, and is none of the console's.)
fn translated(wish: usize, cores: &[u64; CONSOLE_PROCESSORS as usize]) -> Option<usize> {
    let places = (wish != 0 && wish >> CONSOLE_PROCESSORS == 0).then(|| cores.iter().enumerate().filter(move |(n, _)| wish >> n & 1 != 0))?;
    Some(places.fold(0, |all, (_, c)| all | *c as usize))
}

/// What Windows says of the PC by `relation`: each entry's bytes.
fn described(relation: LOGICAL_PROCESSOR_RELATIONSHIP) -> Vec<Vec<u8>> {
    let mut len = 0u32;
    // SAFETY: with no room it says how much it wants.
    unsafe { GetLogicalProcessorInformationEx(relation, std::ptr::null_mut(), &mut len) };
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: as much room as it wanted, aligned for its masks.
    if len == 0 || unsafe { GetLogicalProcessorInformationEx(relation, words.as_mut_ptr().cast(), &mut len) } == 0 {
        return Vec::new();
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let (mut entries, mut at) = (Vec::new(), 0);
    while at + 8 <= bytes.len() {
        let size = number(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return Vec::new();
        }
        entries.push(bytes[at..at + size].to_vec());
        at += size;
    }
    entries
}

fn number(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0, |v, &b| v << 8 | u64::from(b))
}

/// The PC's cores and caches of the third level as [`select`] wants them. No cores: it does not say, or its processors are in more than one group.
fn topology() -> (Vec<(u8, u64)>, Vec<(u64, u64)>) {
    let mut cores = Vec::new();
    for e in described(RelationProcessorCore) {
        if e.len() < 48 || number(&e, 30, 2) != 1 || number(&e, 40, 2) != 0 {
            return Default::default();
        }
        cores.push((e[9], number(&e, 32, 8)));
    }
    let caches = described(RelationCache).iter().filter(|e| e.len() >= 56 && e[8] == 3 && number(e, 48, 2) == 0).map(|e| (number(e, 12, 4), number(e, 40, 8))).collect();
    (cores, caches)
}

fn off(asked: Option<&str>) -> bool {
    asked.is_some_and(|v| ["0", "off", "false", "no"].iter().any(|o| v.trim().eq_ignore_ascii_case(o)))
}

/// What `LARP_BG_ECORES` leaves of it.
fn wanted(mut found: Placement, mode: Mode, behind: Option<&str>) -> Placement {
    if off(behind) || mode == Mode::Free && behind.map(str::trim) != Some("1") {
        found.behind = None;
    }
    found
}

fn asked() -> Mode {
    static ASKED: OnceLock<Mode> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = std::env::var("LARP_CORES").ok();
        mode(asked.as_deref(), &maker()).unwrap_or_else(|| {
            tracing::warn!("threads: LARP_CORES={} is none of auto, ccd, split, fast, no-lpe, primary, title and free; fast it is", asked.unwrap_or_default());
            Mode::Fast
        })
    })
}

fn listed(mask: Option<usize>) -> String {
    let Some(mask) = mask else { return "-".into() };
    (0..usize::BITS).filter(|n| mask >> n & 1 != 0).map(|n| n.to_string()).collect::<Vec<_>>().join(" ")
}

fn placement() -> Placement {
    static CHOSEN: OnceLock<Placement> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let mode = asked();
        let (mut allowed, mut system) = (0usize, 0usize);
        // SAFETY: this process, and room for both answers.
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut allowed, &mut system) } == 0 {
            return Placement::default();
        }
        let (cores, caches) = topology();
        let at = wanted(select(&cores, &caches, allowed as u64, mode), mode, std::env::var("LARP_BG_ECORES").ok().as_deref());
        let usable: Vec<_> = cores.iter().map(|c| (c.0, c.1 & allowed as u64)).collect();
        let chosen = frame_placement(at, &usable, mode, &maker(), std::env::var("LARP_PC_PLACEMENT_OPT").ok().as_deref());
        tracing::info!(
            ?mode,
            game = listed(chosen.bound.or(chosen.better)),
            renderer = listed(chosen.ours.or(chosen.bound).or(chosen.better)),
            "threads that draw" = listed(chosen.recording),
            "work ahead" = listed(chosen.behind),
            "draw and record ideals" = listed((chosen.ideals != 0).then_some(chosen.ideals)),
            "main and queue preference" = listed(chosen.front),
            of = allowed.count_ones(),
            "threads: the processors each kind is held on (-: any); ideals and preferences are hints"
        );
        chosen
    })
}

/// Fewer than these are no place for work that took four and a half processors on a laptop.
const ENOUGH_SLOWER: u32 = 4;

/// All of the slower processors of an Intel that has two kinds, for the driver's threads that compile behind the game. `None`: it has one kind, too few
/// slower ones, or another `maker`: AMD's smaller cores are of the same make, and Windows spreads the threads over all of them.
///
/// Unlike [`Placement::behind`] these are also there where nothing else is held anywhere, and the ones away from the large cache count too.
fn slower_ones(cores: &[(u8, u64)], allowed: u64, maker: &[u8]) -> Option<usize> {
    let fastest = cores.iter().map(|c| c.0).max()?;
    let slow = cores.iter().filter(|c| c.0 < fastest).fold(0, |all, c| all | c.1) & allowed;
    (maker == b"GenuineIntel" && slow.count_ones() >= ENOUGH_SLOWER).then_some(slow as usize)
}

/// This PC's [`slower_ones`], of the processors the program may use.
pub(crate) fn slower_of_two_kinds(allowed: usize) -> Option<usize> {
    slower_ones(&topology().0, allowed as u64, &maker())
}

/// The thread stays on these processors.
fn hold(thread: HANDLE, mask: usize) -> usize {
    // SAFETY: a thread of this process, and processors of its own.
    let before = unsafe { SetThreadAffinityMask(thread, mask) };
    if before == 0 {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("threads: Windows does not hold a thread where it should run: {}", std::io::Error::last_os_error()));
    }
    before
}

/// The thread had better run on these, says Windows 11 (older ones do not have the call).
fn prefer(thread: HANDLE, mask: usize) {
    type Set = unsafe extern "system" fn(HANDLE, *const GROUP_AFFINITY, u16) -> i32;
    static SET: OnceLock<Option<Set>> = OnceLock::new();
    let set = SET.get_or_init(|| {
        // SAFETY: a library that is always there, a name with its end, and the function's documented shape.
        unsafe {
            let there = GetProcAddress(GetModuleHandleW(windows_sys::w!("kernel32.dll")), windows_sys::s!("SetThreadSelectedCpuSetMasks"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Set>(there))
        }
    });
    if let Some(set) = set {
        let masks = GROUP_AFFINITY { Mask: mask, Group: 0, Reserved: [0; 3] };
        // SAFETY: a thread of this process, and one mask.
        unsafe { set(thread, &masks, 1) };
    }
}

/// The thread is never slowed down to save power, whatever Windows takes its window for.
fn full_speed(thread: HANDLE) {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| !std::env::var("LARP_DISABLE_ECOQOS").is_ok_and(|v| off(Some(&v)) || v.trim().eq_ignore_ascii_case("allow"))) {
        return;
    }
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: a thread of this process; the state outlives the call. (Older versions of Windows refuse it, and nothing changes.)
    unsafe { SetThreadInformation(thread, ThreadPowerThrottling, (&raw const state).cast(), size_of_val(&state) as u32) };
}

fn start(thread: HANDLE, bound: Option<usize>, preferred: Option<usize>) {
    if let Some(mask) = bound {
        hold(thread, mask);
    } else if let Some(mask) = preferred {
        prefer(thread, mask);
    }
    full_speed(thread);
}

/// A thread of the game's, before it runs. `what`: where the engine's own threads begin, as an offset in the program.
pub(crate) fn begins(thread: HANDLE, what: Option<usize>) {
    begin_at(thread, what, placement());
}

fn begin_at(thread: HANDLE, what: Option<usize>, at: Placement) {
    start(thread, at.bound, at.recording.filter(|_| draws(what)).or(at.better));
    if at.ideals != 0 && draws(what) {
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static NEXT_RECORDING: AtomicU32 = AtomicU32::new(1);
        let index = if what == Some(DRAWS) { 0 } else { NEXT_RECORDING.fetch_add(1, Relaxed) };
        if let Some(cpu) = ideal(at.ideals, index) {
            // SAFETY: a thread of this process and an allowed group-zero processor. A refused hint leaves affinity intact.
            if unsafe { SetThreadIdealProcessor(thread, cpu) } == u32::MAX {
                static SAID: std::sync::Once = std::sync::Once::new();
                let why = std::io::Error::last_os_error();
                SAID.call_once(|| tracing::warn!(cpu, %why, "threads: Windows refused the ideal processor hint"));
            }
        }
    }
}

/// The calling thread is one of the renderer's that a frame waits for.
pub(crate) fn in_front() {
    let at = placement();
    // SAFETY: the calling thread.
    start(unsafe { GetCurrentThread() }, at.ours.or(at.bound), at.front.or(at.better));
}

/// The calling thread does little, but a frame may wait for it: it goes before the engine's workers. They spin while they wait, and where there are
/// more of them than processors, whoever has the same rank stands aside until Windows takes one of them off: up to 90 ms.
pub(crate) fn waited_for() {
    // SAFETY: the calling thread's own.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
}

/// The processors for the threads that decode the sound, of those the renderer's have; `None`: any. (Every one of them where the renderer's are not bound,
/// as they do less than a tenth of one.)
fn for_sound(asked: Option<&str>, held: Option<usize>, cores: &[(u8, u64)]) -> Option<usize> {
    match asked.map(str::trim) {
        Some("all") => None,
        Some("primary") => {
            let all = held.map_or(u64::MAX, |mask| mask as u64);
            let ones = cores.iter().map(|c| c.1 & all).fold(0, |ones, c| ones | c & c.wrapping_neg());
            (ones != 0).then_some(ones as usize).or(held)
        }
        _ => held,
    }
}

/// The calling thread is one of those that decode the sound.
pub(crate) fn sounds() {
    let at = placement();
    let mask = for_sound(Some(crate::settings::sound::cores()), at.ours.or(at.bound), &topology().0);
    // SAFETY: the calling thread.
    let me = unsafe { GetCurrentThread() };
    if let Some(mask) = mask {
        hold(me, mask);
    }
    full_speed(me);
}

/// The calling thread is the program's first one.
pub(crate) fn first() {
    let at = placement();
    // SAFETY: the calling thread.
    start(unsafe { GetCurrentThread() }, at.bound, at.front.or(at.better));
}

// What a thread had before it went [`behind`], while it is there.
thread_local! { static BEFORE: Cell<usize> = const { Cell::new(0) } }

/// Whether the calling thread's work can wait. While one plays it goes to the processors the game's threads leave free, and back for the rest: when a
/// world is loaded everything waits for it.
pub(crate) fn behind(can_wait: bool) {
    let Some(mask) = placement().behind else { return };
    let (before, there) = (BEFORE.get(), can_wait && super::jobs::plays());
    if there == (before != 0) {
        return;
    }
    // SAFETY: the calling thread.
    let was = hold(unsafe { GetCurrentThread() }, if there { mask } else { before });
    if was != 0 {
        BEFORE.set(if there { was } else { 0 });
    }
}

/// The processors the calling thread had before it went [`behind`]; 0: it is not there.
pub(crate) fn before() -> usize {
    BEFORE.get()
}

/// Another thread of ours is waited for now: back it goes to these ([`before`]). (It has to say itself that it is no longer [`behind`].)
pub(crate) fn back(thread: HANDLE, before: usize) {
    if before != 0 {
        hold(thread, before);
    }
}

fn draws(what: Option<usize>) -> bool {
    matches!(what, Some(DRAWS | RECORDS))
}

/// Whether it matters to [`rank`] what this thread is.
pub(crate) fn has_a_rank(what: usize) -> bool {
    matches!(what, DRAWS | RECORDS | WORKS)
}

/// The priority such a thread gets when the engine wishes for this one. (The highest of all is the sound's, and stays.)
pub(crate) fn rank(what: Option<usize>, wish: i32) -> i32 {
    match what {
        _ if draws(what) && wish < THREAD_PRIORITY_HIGHEST => THREAD_PRIORITY_HIGHEST,
        Some(WORKS) if wish == THREAD_PRIORITY_HIGHEST => THREAD_PRIORITY_NORMAL,
        _ => wish,
    }
}

/// The slower processors too for a worker of the engine's (`LARP_JOB_CORES=all`), which is known by what it wishes for.
pub(crate) fn widen(thread: HANDLE, what: Option<usize>, wish: i32) {
    static MASK: OnceLock<Option<usize>> = OnceLock::new();
    if what == Some(WORKS)
        && wish == THREAD_PRIORITY_HIGHEST
        && let Some(mask) = *MASK.get_or_init(|| wider(placement(), std::env::var("LARP_JOB_CORES").ok().as_deref()))
    {
        hold(thread, mask);
    }
}

fn wider(at: Placement, asked: Option<&str>) -> Option<usize> {
    let all = asked.is_some_and(|v| v.trim().eq_ignore_ascii_case("all"));
    if all && at.slower { Some(at.bound? | at.behind?) } else { None }
}

/// How many processors the engine's threads have.
pub(crate) fn frame_threads() -> usize {
    placement().bound.map_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()), |mask| mask.count_ones() as usize)
}

/// Whether this PC is a hybrid whose faster cores cannot hold all of the game's threads alone, so
/// the engine's workers share the slower E-cores with [`behind`] threads (e.g. 6P+4E / 6P+8E).
pub(crate) fn shared_behind() -> bool {
    let at = placement();
    at.bound.is_none() && at.slower
}

/// How high a thread may stand. Where there are few processors, the engine's many far above the rest would leave the driver's none.
pub(crate) fn at_most(wish: i32) -> i32 {
    static MOST: OnceLock<Option<i32>> = OnceLock::new();
    let most = *MOST.get_or_init(|| {
        most(std::env::var("LARP_TITLE_PRIORITY_MAX").ok().as_deref(), frame_threads())
    });
    if wish >= THREAD_PRIORITY_TIME_CRITICAL { wish } else { most.map_or(wish, |most| wish.min(most)) }
}

fn most(asked: Option<&str>, processors: usize) -> Option<i32> {
    let asked = asked.map(str::trim);
    if asked.is_some_and(|v| ["off", "none"].iter().any(|o| v.eq_ignore_ascii_case(o))) {
        return None;
    }
    asked.and_then(|v| v.parse::<i32>().ok()).map(|v| v.clamp(-2, 15)).or((processors <= 12).then_some(THREAD_PRIORITY_ABOVE_NORMAL))
}

/// The offset in the program where a thread really begins, if the engine begins it: it does so at one place, with a block whose first word says it.
///
/// # Safety
/// `base`: the program of the build this is for; `own`: what it gives the thread, which has not run yet.
pub(crate) unsafe fn what(base: usize, routine: usize, own: *const c_void) -> Option<usize> {
    const BEGINS: usize = 0x221_5EA0;
    // SAFETY: by contract; what begins there reads the same word.
    (base != 0 && routine == base + BEGINS && !own.is_null()).then(|| unsafe { own.cast::<usize>().read_unaligned() }.wrapping_sub(base))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` cores of a class, with `threads` processors each, from processor `first` on.
    fn cores(class: u8, first: u32, n: u32, threads: u32) -> Vec<(u8, u64)> {
        (0..n).map(|i| (class, ((1u64 << threads) - 1) << (first + i * threads))).collect()
    }

    fn placed(parts: &[Vec<(u8, u64)>], caches: &[(u64, u64)]) -> Placement {
        let cores = parts.concat();
        let all = cores.iter().fold(0, |all, c| all | c.1);
        select(&cores, caches, all, Mode::Auto)
    }

    #[test]
    fn a_12900k_keeps_the_game_on_its_fast_cores() {
        let at = placed(&[cores(1, 0, 8, 2), cores(0, 16, 8, 1)], &[(30, 0xFF_FFFF)]);
        assert_eq!(at, Placement { bound: Some(0xFFFF), recording: None, behind: Some(0xFF_0000), slower: true, ..Default::default() });
        assert_eq!((wider(at, None), wider(at, Some(" ALL "))), (None, Some(0xFF_FFFF)));
        // (With its slower ones turned off there is nothing to choose.)
        assert_eq!(placed(&[cores(0, 0, 8, 2)], &[(30, 0xFFFF)]), Placement::default());
        // Restricted from outside to four slow ones and all fast ones.
        assert_eq!(select(&[cores(1, 0, 8, 2), cores(0, 16, 8, 1)].concat(), &[(30, 0xFF_FFFF)], 0xF_FFFF, Mode::Auto).behind, Some(0xF_0000));
    }

    #[test]
    fn too_few_fast_ones_hold_nothing_but_draw_better() {
        // 13600K: six with two each, eight slower.
        let at = placed(&[cores(1, 0, 6, 2), cores(0, 12, 8, 1)], &[(24, 0xF_FFFF)]);
        assert_eq!(at, Placement { bound: None, recording: Some(0xFFF), behind: Some(0xF_F000), slower: true, ..Default::default() });
        assert_eq!(wider(at, Some("all")), None);
        // Four slower ones only.
        assert_eq!(placed(&[cores(1, 0, 6, 2), cores(0, 12, 4, 1)], &[(20, 0xFFFF)]).recording, None);
    }

    #[test]
    fn the_newer_intels_go_where_their_kind_does() {
        // 13900K and 14900K: eight fast with two each, sixteen slower.
        let at = placed(&[cores(1, 0, 8, 2), cores(0, 16, 16, 1)], &[(36, 0xFFFF_FFFF)]);
        assert_eq!(at, Placement { bound: Some(0xFFFF), behind: Some(0xFFFF_0000), slower: true, ..Default::default() });
        // Core Ultra with eight fast of one each and sixteen slower: eight are too few to hold everybody, so those that draw had better be there.
        // (Windows numbers the two kinds in turns.)
        let mixed: Vec<_> = (0..24).map(|n| (u8::from(matches!(n, 0 | 1 | 10..=13 | 22 | 23)), 1 << n)).collect();
        let at = placed(&[mixed], &[(36, 0xFF_FFFF)]);
        assert_eq!(at, Placement { recording: Some(0xC0_3C03), behind: Some(0x3F_C3FC), slower: true, ..Default::default() });
    }

    #[test]
    fn slow_ones_away_from_the_cache_take_nothing() {
        // Six fast, eight slower beside them, two far off.
        let at = placed(&[cores(2, 0, 6, 2), cores(1, 12, 8, 1), cores(0, 20, 2, 1)], &[(24, 0xF_FFFF)]);
        assert_eq!(at.behind, Some(0xF_F000));
    }

    #[test]
    fn the_drivers_threads_have_all_slower_ones_of_an_intel() {
        const INTEL: &[u8] = b"GenuineIntel";
        let whole = u64::MAX;
        // 13900H: six fast with two each, eight slower.
        let laptop = [cores(1, 0, 6, 2), cores(0, 12, 8, 1)].concat();
        assert_eq!(slower_ones(&laptop, whole, INTEL), Some(0xF_F000));
        // 14900K, and a Core Ultra with two more away from the large cache.
        assert_eq!(slower_ones(&[cores(1, 0, 8, 2), cores(0, 16, 16, 1)].concat(), whole, INTEL), Some(0xFFFF_0000));
        assert_eq!(slower_ones(&[cores(2, 0, 6, 2), cores(1, 12, 8, 1), cores(0, 20, 2, 1)].concat(), whole, INTEL), Some(0x3F_F000));
        // Only those the program may use, and never too few of them.
        assert_eq!(slower_ones(&laptop, 0xF_0FFF, INTEL), Some(0xF_0000));
        assert_eq!(slower_ones(&laptop, 0x7_0FFF, INTEL), None);
        // One kind, another maker, nothing known.
        assert_eq!(slower_ones(&cores(0, 0, 10, 2), whole, INTEL), None);
        assert_eq!(slower_ones(&laptop, whole, b"AuthenticAMD"), None);
        assert_eq!(slower_ones(&[], whole, INTEL), None);
    }

    #[test]
    fn small_cache_groups_share_the_engine_unless_split_was_requested() {
        let cores = cores(0, 0, 8, 2);
        for caches in [[(16, 0xFF), (16, 0xFF00)], [(16, 0x3333), (16, 0xCCCC)]] {
            assert_eq!(select(&cores, &caches, 0xFFFF, Mode::Auto), Placement::default());
            assert_eq!(select(&cores, &caches, 0xFF3F, Mode::Auto), Placement::default());
            let (game, renderer) = (Some(caches[0].1 as usize), Some(caches[1].1 as usize));
            assert_eq!(select(&cores, &caches, 0xFFFF, Mode::Split), Placement { bound: game, ours: renderer, behind: renderer, ..Default::default() });
        }
    }

    #[test]
    fn an_amd_of_two_halves_keeps_the_game_on_one() {
        let (low, high) = (0xFFFF_u64, 0xFFFF_0000_u64);
        let both = [cores(0, 0, 16, 2)];
        let of = |a, b| placed(&both, &[(a, low), (b, high)]);
        assert_eq!(of(96, 32), Placement { bound: Some(low as usize), recording: None, behind: Some(high as usize), ..Default::default() });
        assert_eq!(of(32, 96).bound, Some(high as usize));
        assert_eq!(of(32, 32).bound, Some(low as usize));
        assert_eq!(wider(of(96, 32), Some("all")), None, "the other half has a cache of its own");
        // Halves of six: the engine on one, the renderer on the other. One half has nothing to choose.
        for (a, b, first) in [(32, 32, 0xFFF), (96, 32, 0xFFF), (32, 96, 0xFF_F000)] {
            let at = placed(&[cores(0, 0, 12, 2)], &[(a, 0xFFF), (b, 0xFF_F000)]);
            let rest = Some(0xFF_FFFF & !first);
            assert_eq!(at, Placement { bound: Some(first), ours: rest, behind: rest, ..Default::default() });
        }
        assert_eq!(select(&cores(0, 0, 12, 2), &[(32, 0xFFF), (32, 0xFF_F000)], 0xFF_FFFF, Mode::Fast), Placement::default());
        // (Only a part of the first half is the process's.)
        assert_eq!(select(&cores(0, 0, 12, 2), &[(32, 0xFFF), (32, 0xFF_F000)], 0xFF_F003, Mode::Auto).bound, None);
        assert_eq!(placed(&[cores(0, 0, 8, 2)], &[(96, low)]), Placement::default());
    }

    #[test]
    fn a_larger_cache_holds_the_game_from_eight_processors() {
        // 7950X3D with SMT off: eight and eight, one with the larger cache.
        let (low, high) = (0xFF_u64, 0xFF00_u64);
        let both = cores(0, 0, 16, 1);
        for (a, b, first, other) in [(96, 32, low, high), (32, 96, high, low)] {
            let caches = [(a, low), (b, high)];
            let at = select(&both, &caches, 0xFFFF, Mode::Auto);
            assert_eq!(at, Placement { bound: Some(first as usize), behind: Some(other as usize), ..Default::default() });
            assert_eq!(select(&both, &caches, 0xFFFF, Mode::Fast), Placement { bound: Some(first as usize), ..Default::default() });
        }
        // Seven of its processors are the process's.
        assert_eq!(select(&both, &[(96, low), (32, high)], 0xFF7F, Mode::Auto).bound, None);
        // Alike caches, and six with the larger one.
        assert_eq!(select(&both, &[(32, low), (32, high)], 0xFFFF, Mode::Auto), Placement::default());
        assert_eq!(select(&cores(0, 0, 12, 1), &[(96, 0x3F), (32, 0xFC0)], 0xFFF, Mode::Auto), Placement::default());
    }

    #[test]
    fn nothing_known_binds_nothing() {
        assert_eq!(select(&[], &[], 0xFF, Mode::Auto), Placement::default());
        assert_eq!(placed(&[cores(1, 0, 8, 2), cores(0, 16, 8, 1)], &[]), Placement { bound: Some(0xFFFF), ..Default::default() });
    }

    #[test]
    fn it_can_be_left_out() {
        let (cores, caches) = ([cores(1, 0, 8, 2), cores(0, 16, 8, 1)].concat(), [(30, 0xFF_FFFF)]);
        let of = |mode, behind| wanted(select(&cores, &caches, 0xFF_FFFF, mode), mode, behind);
        let found = of(Mode::Auto, None);
        assert_eq!(of(Mode::Fast, Some("0")), Placement { behind: None, ..found });
        assert_eq!(of(Mode::Free, None), Placement { slower: true, ..Default::default() });
        assert_eq!(of(Mode::Free, Some("1")), Placement { bound: None, ..found });
        assert_eq!(of(Mode::Primary, None), Placement { bound: Some(0x5555), ..found });
        assert_eq!(of(Mode::Title, None), Placement { bound: None, ..found });
    }

    #[test]
    fn it_can_be_said_otherwise() {
        let (amd, intel) = (b"AuthenticAMD", b"GenuineIntel");
        assert_eq!([None, Some(" CCD "), Some("split"), Some("no_lpe"), Some("x")].map(|a| mode(a, amd)), [
            Some(Mode::Auto),
            Some(Mode::Auto),
            Some(Mode::Split),
            Some(Mode::Fast),
            None
        ]);
        assert_eq!([Some("split"), Some("no-lpe"), Some("Free")].map(|a| mode(a, intel)), [Some(Mode::Fast), Some(Mode::NoLpe), Some(Mode::Free)]);
        assert!([amd, intel].contains(&&maker()) || cfg!(not(windows)), "{:?}", maker());
    }

    #[test]
    fn an_amd_of_two_halves_can_be_split() {
        let both = [cores(0, 0, 16, 2)].concat();
        let caches = [(32, 0xFFFF), (32, 0xFFFF_0000)];
        let split = select(&both, &caches, 0xFFFF_FFFF, Mode::Split);
        assert_eq!(split, Placement { bound: Some(0xFFFF), ours: Some(0xFFFF_0000), behind: Some(0xFFFF_0000), ..Default::default() });
        assert_eq!(select(&both, &caches, 0xFFFF_FFFF, Mode::Fast), Placement { bound: Some(0xFFFF), ..Default::default() });
        // Halves of six, of which one may have the larger cache.
        let both = [cores(0, 0, 12, 2)].concat();
        for (caches, first) in [([(32, 0xFFF), (32, 0xFF_F000)], 0xFFF), ([(32, 0xFFF), (96, 0xFF_F000)], 0xFF_F000)] {
            let split = select(&both, &caches, 0xFF_FFFF, Mode::Split);
            assert_eq!((split.bound, split.ours), (Some(first), Some(0xFF_FFFF & !first)));
        }
        // One half has nothing to split.
        assert_eq!(select(&cores(0, 0, 8, 2), &[(96, 0xFFFF)], 0xFFFF, Mode::Split), Placement::default());
    }

    #[test]
    fn the_slowest_can_be_left_out() {
        // Six fast, eight slower beside them, two far off.
        let all = [cores(2, 0, 6, 2), cores(1, 12, 8, 1), cores(0, 20, 2, 1)].concat();
        let of = |mode| select(&all, &[(24, 0xF_FFFF)], 0x3F_FFFF, mode);
        assert_eq!((of(Mode::NoLpe).bound, of(Mode::NoLpe).better, of(Mode::Fast).better), (None, Some(0xF_FFFF), None));
        assert_eq!((of(Mode::Auto).bound, of(Mode::Auto).better), (None, Some(0xF_FFFF)));
    }

    #[test]
    fn a_processor_of_the_consoles_is_a_core_here() {
        assert_eq!(cores_for_each(&cores(0, 0, 12, 2)), None);
        let each = cores_for_each(&cores(0, 0, 16, 2)).unwrap();
        assert_eq!([0, 0b1, 0b1_0010_0000_0000, 1 << 14, 0xFFFF_FFFF].map(|wish| translated(wish, &each)), [None, Some(3), Some(3 << 18 | 3 << 24), None, None]);
    }

    #[test]
    fn the_sound_goes_where_the_renderer_does_unless_it_is_said_otherwise() {
        // Eight cores of two processors each, of which the renderer has the first four.
        let all = cores(0, 0, 8, 2);
        assert_eq!(for_sound(None, None, &all), None);
        assert_eq!(for_sound(None, Some(0xFF), &all), Some(0xFF));
        assert_eq!(for_sound(Some("fast"), Some(0xFF), &all), Some(0xFF));
        assert_eq!(for_sound(Some("primary"), Some(0xFF), &all), Some(0x55));
        assert_eq!(for_sound(Some(" primary "), None, &all), Some(0x5555));
        assert_eq!(for_sound(Some("primary"), None, &[]), None);
        assert_eq!(for_sound(Some("all"), Some(0xFF), &all), None);
    }

    #[test]
    fn those_that_draw_go_before_the_workers() {
        let (high, critical) = (THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL);
        for drawing in [DRAWS, RECORDS] {
            assert_eq!([0, 1, high, critical].map(|wish| rank(Some(drawing), wish)), [high, high, high, critical]);
        }
        assert_eq!([-1, 1, high, critical].map(|wish| rank(Some(WORKS), wish)), [-1, 1, 0, critical]);
        assert_eq!([-1, 0, high].map(|wish| rank(None, wish)), [-1, 0, high]);
    }

    #[test]
    fn few_processors_hold_priorities_down() {
        assert_eq!([(None, 12), (None, 16), (Some("off"), 8), (Some("0"), 24), (Some("99"), 8), (Some("x"), 8)].map(|(a, n)| most(a, n)), [
            Some(1),
            None,
            None,
            Some(0),
            Some(15),
            Some(1)
        ]);
        assert_eq!(at_most(THREAD_PRIORITY_TIME_CRITICAL), THREAD_PRIORITY_TIME_CRITICAL);
    }

    #[test]
    fn intel_auto_prefers_fast_queues_but_spreads_recorders_only_on_request() {
        for (p, e) in [(8, 8), (8, 16), (6, 8)] {
            let cores = [cores(1, 0, p, 2), cores(0, 2 * p, e, 1)].concat();
            let all = (1u64 << (2 * p + e)) - 1;
            let at = select(&cores, &[(24, all)], all, Mode::Auto);
            let auto = frame_placement(at, &cores, Mode::Auto, b"GenuineIntel", None);
            assert_eq!(auto, Placement { front: (p == 6).then_some(0xFFF), ..at });
            let with = frame_placement(at, &cores, Mode::Auto, b"GenuineIntel", Some(" 1 "));
            let ideals = with.ideals;
            assert_eq!(with, Placement { ideals, ..auto });
            assert_eq!(ideals & at.behind.unwrap(), 0);
            for i in 0..p {
                assert_eq!(ideal(ideals, i), Some(i * 2));
            }
            assert_eq!(ideal(ideals, p), None);
            assert_eq!(ideal(ideals, u32::MAX), None);
        }
    }

    #[test]
    fn ideal_processors_follow_physical_cores_and_the_process_mask() {
        // Eight P-cores with non-adjacent siblings. Only the second sibling of the first core is allowed.
        let mut parts: Vec<_> = (0..8).map(|i| (1, 0x101 << i)).collect();
        parts.extend(cores(0, 16, 8, 1));
        let at = select(&parts, &[(30, 0xFF_FFFF)], 0xFF_FFFE, Mode::Auto);
        assert_eq!(frame_placement(at, &parts, Mode::Auto, b"GenuineIntel", Some("1")).ideals, 0x1FE);
        let ultra = [cores(1, 0, 8, 1), cores(0, 8, 16, 1)].concat();
        let at = select(&ultra, &[(30, 0xFF_FFFF)], 0xFF_FFFF, Mode::Auto);
        assert_eq!(frame_placement(at, &ultra, Mode::Auto, b"GenuineIntel", Some("1")), at);
    }

    #[test]
    fn rollback_and_manual_placement_leave_the_frame_threads_alone() {
        let parts = [cores(1, 0, 6, 2), cores(0, 12, 8, 1)].concat();
        let at = select(&parts, &[(24, 0xF_FFFF)], 0xF_FFFF, Mode::Auto);
        for opt in ["0", " Off ", "false", "no"] {
            assert_eq!(frame_placement(at, &parts, Mode::Auto, b"GenuineIntel", Some(opt)), at);
        }
        for mode in [Mode::Free, Mode::Title, Mode::Primary, Mode::Fast, Mode::NoLpe, Mode::Split] {
            assert_eq!(frame_placement(at, &parts, mode, b"GenuineIntel", Some("1")), at);
        }
        assert_eq!(frame_placement(at, &parts, Mode::Auto, b"AuthenticAMD", Some("1")), at);
        assert_eq!(frame_placement(Placement::default(), &[], Mode::Auto, b"GenuineIntel", Some("1")), Placement::default());
    }

    /// An Intel's placement without `LARP_PC_PLACEMENT_OPT`, which must not depend on the request, and with it at `1`.
    fn intel(parts: &[(u8, u64)], cache: u64) -> (Placement, Placement) {
        let all = parts.iter().fold(0, |all, c| all | c.1);
        let at = select(parts, &[(24, cache)], all, Mode::Auto);
        assert_eq!(frame_placement(at, parts, Mode::Auto, b"GenuineIntel", None), at);
        (at, frame_placement(at, parts, Mode::Auto, b"GenuineIntel", Some("1")))
    }

    #[test]
    fn six_and_four_prefer_the_fast_cores_only_on_request() {
        let parts = [cores(1, 0, 6, 2), cores(0, 12, 4, 1)].concat();
        let (at, with) = intel(&parts, 0xFFFF);
        assert_eq!(at, Placement { behind: Some(0xF000), slower: true, ..Default::default() });
        assert_eq!(with, Placement { front: Some(0xFFF), ..at });
    }

    #[test]
    fn eight_and_sixteen_stay_bound_to_the_fast_cores() {
        let parts = [cores(1, 0, 8, 2), cores(0, 16, 16, 1)].concat();
        let all = 0xFFFF_FFFF;
        let at = select(&parts, &[(36, all)], all, Mode::Auto);
        assert_eq!(at, Placement { bound: Some(0xFFFF), behind: Some(0xFFFF_0000), slower: true, ..Default::default() });
        assert_eq!(frame_placement(at, &parts, Mode::Auto, b"GenuineIntel", None), at);
        assert_eq!(frame_placement(at, &parts, Mode::Auto, b"GenuineIntel", Some("1")), Placement { ideals: 0x5555, ..at });
    }

    #[test]
    fn a_small_hybrid_without_smt_prefers_the_fast_cores_only_on_request() {
        let parts = [cores(1, 0, 8, 1), cores(0, 8, 8, 1)].concat();
        let (at, with) = intel(&parts, 0xFFFF);
        assert_eq!(at, Placement { behind: Some(0xFF00), slower: true, ..Default::default() });
        assert_eq!(with, Placement { front: Some(0xFF), ..at });
    }

    #[test]
    fn a_core_ultra_keeps_its_low_power_cores_out_of_the_preferences() {
        // Six fast and eight slower beside the large cache, two low-power ones away from it; one processor each.
        let parts = [cores(2, 0, 6, 1), cores(1, 6, 8, 1), cores(0, 14, 2, 1)].concat();
        let (at, with) = intel(&parts, 0x3FFF);
        assert_eq!(at, Placement { behind: Some(0x3FC0), slower: true, better: Some(0x3FFF), ..Default::default() });
        assert_eq!(with, Placement { front: Some(0x3F), ..at });
        // The first fast one is not the program's.
        let usable: Vec<_> = parts.iter().map(|c| (c.0, c.1 & 0xFFFE)).collect();
        let at = select(&parts, &[(24, 0x3FFF)], 0xFFFE, Mode::Auto);
        assert_eq!(frame_placement(at, &usable, Mode::Auto, b"GenuineIntel", Some("1")).front, Some(0x3E));
    }

    #[test]
    fn an_x3d_keeps_the_game_beside_its_large_cache_whatever_is_requested() {
        // 7950X3D and 7900X3D, with the large cache on either half.
        for half in [8, 6] {
            let parts = cores(0, 0, 2 * half, 2);
            let (low, high) = ((1u64 << (2 * half)) - 1, ((1u64 << (2 * half)) - 1) << (2 * half));
            for (caches, large, small) in [([(96, low), (32, high)], low, high), ([(32, low), (96, high)], high, low)] {
                let at = select(&parts, &caches, low | high, Mode::Auto);
                // Halves of six also give the renderer the other one.
                let ours = (half == 6).then_some(small as usize);
                assert_eq!(at, Placement { bound: Some(large as usize), behind: Some(small as usize), ours, ..Default::default() });
                assert_eq!(frame_placement(at, &parts, Mode::Auto, b"AuthenticAMD", Some("1")), at);
            }
        }
    }

    #[test]
    fn windows_accepts_the_draw_hint_and_keeps_the_full_pool() {
        std::thread::spawn(|| {
            let at = placement();
            let Some(cpu) = ideal(at.ideals, 0) else { return };
            // SAFETY: only query or change this short-lived test thread.
            unsafe {
                let me = GetCurrentThread();
                let mut before = GROUP_AFFINITY::default();
                assert_ne!(GetThreadGroupAffinity(me, &mut before), 0);
                begins(me, Some(DRAWS));
                let mut now = GROUP_AFFINITY::default();
                assert_ne!(GetThreadGroupAffinity(me, &mut now), 0);
                assert_eq!(now.Mask, at.bound.unwrap_or(before.Mask));
                assert_eq!(SetThreadIdealProcessor(me, cpu), cpu);
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn queue_preference_selects_cpu_sets_without_narrowing_affinity() {
        std::thread::spawn(|| {
            // SAFETY: all calls refer to the current thread, with local output buffers. Older Windows lacks the setter.
            unsafe {
                if GetProcAddress(GetModuleHandleW(windows_sys::w!("kernel32.dll")), windows_sys::s!("SetThreadSelectedCpuSetMasks")).is_none() {
                    return;
                }
                let me = GetCurrentThread();
                let mut before = GROUP_AFFINITY::default();
                assert_ne!(GetThreadGroupAffinity(me, &mut before), 0);
                if before.Group != 0 || before.Mask.count_ones() < 2 {
                    return;
                }
                let preferred = before.Mask & (before.Mask - 1);
                start(me, None, Some(preferred));
                let mut ids = [0; 64];
                let mut count = 0;
                assert_ne!(GetThreadSelectedCpuSets(me, ids.as_mut_ptr(), ids.len() as u32, &mut count), 0);
                assert_eq!(count, preferred.count_ones());
                let mut after = GROUP_AFFINITY::default();
                assert_ne!(GetThreadGroupAffinity(me, &mut after), 0);
                assert_eq!(after.Mask, before.Mask);
            }
        })
        .join()
        .unwrap();
    }

    /// CPU-only scheduling probes. Run each in a fresh process with LARP_PC_PLACEMENT_OPT=0 and 1.
    /// Timing is diagnostic only, never a CI threshold.
    #[test]
    #[ignore]
    fn placement_wave_probe() {
        let at = placement();
        if let Some(mask) = at.bound.filter(|_| at.slower && maker() == *b"GenuineIntel") {
            recording_waves::<7>(at, mask);
        }
    }

    /// Eight synchronous recording workers on six SMT P-cores plus eight E-cores. On a larger hybrid,
    /// restrict just the test workers to that subset. This simulates the topology, not GPU or driver work.
    #[test]
    #[ignore]
    fn six_core_wave_probe() {
        let (mut allowed, mut system) = (0, 0);
        // SAFETY: current process and valid output buffers.
        assert_ne!(unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut allowed, &mut system) }, 0);
        let (cores, caches) = topology();
        let Some(fastest) = cores.iter().map(|c| c.0).max() else { return };
        let available = cores.iter().copied().filter(|c| c.1 & allowed as u64 == c.1);
        let fast = available.clone().filter(|c| c.0 == fastest && c.1.count_ones() == 2).take(6);
        let slow = available.filter(|c| c.0 < fastest && c.1.count_ones() == 1).take(8);
        let subset: Vec<_> = fast.chain(slow).collect();
        let mask = subset.iter().fold(0, |m, c| m | c.1);
        if mask.count_ones() != 20 || maker() != *b"GenuineIntel" {
            return;
        }
        let at = select(&subset, &caches, mask, Mode::Auto);
        assert_eq!(at.recording.map(usize::count_ones), Some(12));
        let at = frame_placement(at, &subset, Mode::Auto, &maker(), std::env::var("LARP_PC_PLACEMENT_OPT").ok().as_deref());
        recording_waves::<8>(at, mask as usize);
    }

    fn recording_waves<const WORKERS: usize>(at: Placement, allowed: usize) {
        use std::sync::{Arc, Barrier};
        use std::time::Instant;
        const WAVES: usize = 2048;
        let mask = at.bound.or(at.recording).unwrap();
        let cores: Vec<_> = topology().0.iter().map(|c| c.1 as usize & mask).filter(|&m| m != 0).collect();
        let wave = Arc::new(Barrier::new(WORKERS + 1));
        let handles: Vec<_> = (0..WORKERS).map(|_| {
            let wave = wave.clone();
            std::thread::spawn(move || {
                // SAFETY: only this short-lived worker, at the game's recording priority.
                let configured = unsafe {
                    let me = GetCurrentThread();
                    let restricted = at.bound.is_some() || hold(me, allowed) != 0;
                    begin_at(me, Some(RECORDS), at);
                    SetThreadPriority(me, rank(Some(RECORDS), 0)) != 0 && restricted
                };
                let mut used = [0; WAVES];
                for cpu in &mut used {
                    wave.wait();
                    // SAFETY: query the calling processor at the start of each burst.
                    *cpu = unsafe { GetCurrentProcessorNumber() };
                    let mut hash = 1u64;
                    for _ in 0..40_000 {
                        hash = std::hint::black_box(hash.wrapping_mul(13).rotate_left(7));
                    }
                    wave.wait();
                }
                // Check after the last barrier so a failed call cannot strand the other workers.
                assert!(configured);
                used
            })
        }).collect();
        let mut times = Vec::new();
        for _ in 0..WAVES {
            std::thread::sleep(std::time::Duration::from_millis(1));
            let then = Instant::now();
            wave.wait();
            wave.wait();
            times.push(then.elapsed().as_micros());
        }
        let used = handles.into_iter().map(|h| h.join().unwrap()).collect::<Vec<_>>();
        let width: usize = (0..WAVES).map(|i| cores.iter().filter(|&&m| used.iter().any(|u| m & (1 << u[i]) != 0)).count()).sum();
        let slow = used.iter().flatten().filter(|&&cpu| mask & (1 << cpu) == 0).count();
        // Preserve chronological order for adjacent deltas before sorting for the two F9 tail means.
        let mut deltas: Vec<_> = times.windows(2).map(|w| w[0].abs_diff(w[1])).collect();
        deltas.sort_unstable();
        times.sort_unstable();
        let tail = |n: usize| times[WAVES - n..].iter().sum::<u128>() / n as u128;
        eprintln!("workers={WORKERS} ideals={:#x} mean P-cores={:.2} off-pool starts={slow} median={} p95={} delta_p95={} slowest 1%={} 0.1%={} us",
            at.ideals, width as f64 / WAVES as f64, times[WAVES / 2], times[WAVES * 95 / 100], deltas[deltas.len() * 95 / 100],
            tail(WAVES.div_ceil(100)), tail(WAVES.div_ceil(1000)));
    }

    #[test]
    fn this_pc_takes_it() {
        std::thread::spawn(|| {
            in_front();
            let (cores, _) = topology();
            let mut now = GROUP_AFFINITY::default();
            // SAFETY: the calling thread, and room for the answer.
            assert_ne!(unsafe { GetThreadGroupAffinity(GetCurrentThread(), &mut now) }, 0);
            if !cores.is_empty() && let Some(mask) = placement().bound {
                assert_eq!(now.Mask, mask);
            }
        })
        .join()
        .unwrap();
    }
}
