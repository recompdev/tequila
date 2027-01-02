//! Where the time of the title's update tick goes (docs/PC_SYSTEM.md, "The update tick"): only with `LARP_UPDATE_PROFILE=<file>`.
//!
//! The tick (`+0x812620`) runs 32 systems one after another on one thread, and a good part of them do nothing but wait for a graph of jobs the workers
//! run (`+0x5098940`: a plain wait at an event, the thread helps with none of them). Whoever only looks at that thread is told that it waits. So a thread
//! of ours looks at it every millisecond (`LARP_UPDATE_SAMPLE_US`), and where it waits inside its tick, at the title's workers too: the time of that look
//! then goes to the jobs that run, in equal parts. What comes out adds up to the whole tick, and what is at its top is what the tick is long with.
//!
//! A look counts for the time since the look before it: one that reads fifteen workers' stacks comes later than one that reads none, and with a look
//! a piece the waits without workers (for the render thread) had a fifth too much. The engine runs most of its jobs through three functions that only
//! call somebody else's (a piece of a batch, the nodes of a graph, a task with children): what they call has a table of its own. And the sound mixer's
//! worker, which the tick never waits for, is told apart and has no part of a look.
//!
//! Nothing of the title is changed for it, and nothing of ours asks whether it is on: without the variable [`start`] returns before the title runs, and
//! that is all. Threads are known by the functions on their stacks. Where one tick ends and the next begins is read from two words the title keeps
//! itself: the clock before and after it hands a frame to its render thread (`+0x23cf6a0`).
//!
//! Of the last ticks the slowest quarter is also kept apart from the fastest: what they differ in is what makes a tick slow.
//!
//! The file is written anew every few seconds and not at the end only: a benchmark, a crash and the player end the process without a word to anybody.
//!
//! That a thread is told by the title function it runs is after EngineHook's `thread_roles` (GPL-3.0-or-later).
use std::collections::{HashMap, VecDeque};
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use larp_loader::Thread;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW,
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};

use super::title_code::{self, Site};

const FILE: &str = "LARP_UPDATE_PROFILE";
const EVERY: &str = "LARP_UPDATE_SAMPLE_US";
/// Between two looks, in microseconds, and what may be asked for. (Windows ends no wait sooner than after about 500.)
const EVERY_US: u64 = 1_000;
const EVERY_FROM: u64 = 250;
const EVERY_TO: u64 = 50_000;

/// As many frames of a stack as the loader's unwinder gives, the innermost ones.
const DEPTH: usize = 40;
/// A worker that slept and has worked for fewer cycles since still sleeps. (Being stopped costs it some as well.)
const WORKED: u64 = 60_000;
/// How often the file is written.
const WRITTEN: Duration = Duration::from_secs(5);
/// Rows of each table, and the part of a tick from which on a line of the tree is shown, in hundredths.
const ROWS: usize = 30;
const SHOWN: f64 = 1.0;
/// The ticks a tick is compared with to tell whether it is a slow one or a fast one.
const COMPARED: usize = 128;
/// With so many jobs or fewer a wait of the tick's is short of work that can run beside each other, and not of processors.
const FEW: usize = 3;
/// A tick longer than this is no tick of play, in milliseconds.
const BROKEN: f64 = 250.0;
/// Places in the tree, and addresses remembered.
const MOST: usize = 200_000;

// ---- The title's side --------------------------------------------------------------------------------------------------------------------

const TICK: Range<u64> = 0x81_2620..0x81_2764;
/// The function that hands a frame to the render thread ...
const HANDS: Range<u64> = 0x23C_F6A0..0x23C_F7A0;
/// ... and of it what is before the second stamp is stored: the wait for the render thread (its calls return to `+0x23cf71b` and `+0x23cf735`). Behind
/// the stamp the same function runs the sync (`call [rax+0x38]`, which returns to `+0x23cf786`): a join like any other, with the workers' jobs to show.
const HAND_OVER: Range<u64> = HANDS.start..0x23C_F775;
/// The clock before the hand-over and after it.
const STAMPS: [usize; 2] = [0xA21_0D98, 0xA21_0DA0];
/// What a worker's thread runs, and where in it a job returns to.
const WORKER: Range<u64> = 0x221_C1F0..0x221_C3EA;
const JOB: Range<u64> = 0x221_C29C..0x221_C29D;
/// The engine's three functions that run somebody else's as a job: a piece of a batch, the nodes of a graph, and a task with children. Nearly all job
/// time is below them, and none of it is theirs.
const RUNNERS: [u64; 3] = [0x257_0310, 0x6_3CD0, 0x256_FA70];
/// What the sound mixer's worker runs. The tick waits for none of it.
const MIXER: [u64; 3] = [0x537_F810, 0x520_7C00, 0x526_8630];

const SITES: [Site; 4] = [
    // The tick hands its frame over: `mov cl, 1; call +0x23cf6a0`.
    Site { at: 0x81_26A0, bytes: &[0xB1, 0x01, 0xE8, 0xF9, 0xCF, 0xBB, 0x01] },
    // `mov [+0xa210d98], rax`, and the same for +0xa210da0.
    Site { at: 0x23C_F6EA, bytes: &[0x48, 0x89, 0x05, 0xA7, 0x16, 0xE4, 0x07] },
    Site { at: 0x23C_F76E, bytes: &[0x48, 0x89, 0x05, 0x2B, 0x16, 0xE4, 0x07] },
    // `call [rbx]`, the job; `mov r14d, r13d`.
    Site { at: 0x221_C29A, bytes: &[0xFF, 0x13, 0x45, 0x89, 0xEE] },
];

/// The systems of a tick in their order, as the title registers them (`+0x589f120` and `+0x589f200`): the function, and the hash of the name. The first
/// ten are the first pass. (`+0x4380` does nothing: such a system is only there on other platforms, or in other builds.)
const FIRST_PASS: usize = 10;
const SYSTEMS: [(u32, u32); 32] = [
    (0x93_DC10, 0x667F_B370),
    (0x9D_D790, 0xB5DA_66B1),
    (0x1C3_98A0, 0x45B9_50AC),
    (0x21C_6C80, 0x52D5_9C5D),
    (0x2B_5760, 0x59DA_177B),
    (0x33_3C90, 0x2D5B_C9FC),
    (0x1D_A1F0, 0xB1BD_3841),
    (0xBB_C240, 0x09A5_9FF3),
    (0x4380, 0xCFF8_E8F8),
    (0x223_CD30, 0x70B5_BB62),
    (0x4380, 0x5428_3B57),
    (0x6C_3940, 0x95B0_99CD),
    (0x67_B730, 0x4A82_5A8B),
    (0x53_99F0, 0x1B02_D5BB),
    (0x21C_1D50, 0xC5D4_866B),
    (0x35B_B6A0, 0x34E2_5B24),
    (0x553_4C80, 0x568C_A1FA),
    (0x2B4_17B0, 0x0040_1185),
    (0x4A_B570, 0xCFA1_84D1),
    (0xCA_3370, 0x73F6_B337),
    (0xB1_AE00, 0x2497_60F7),
    (0x5D_F580, 0x446B_10E6),
    (0xA0_5770, 0xC685_BAF5),
    (0x1F6_73A0, 0xCC3B_A53A),
    (0xB1_8E00, 0x24F2_C141),
    (0x47_0A10, 0x3D06_8A64),
    (0x1F6_73A0, 0x11A8_5335),
    (0x115_8300, 0x2028_175C),
    (0xA2_D5B0, 0x4819_BF6E),
    (0x243_1600, 0xB80C_6AE8),
    (0x3B2_CD50, 0x2DCD_15D9),
    (0x4380, 0xA7B0_4034),
];

/// Names whose hashes those are.
const NAMES: [(u32, &str); 4] = [(0xB1_AE00, "CTheScripts"), (0x1D_A1F0, "Network"), (0x21C_1D50, "cscene"), (0x243_1600, "audio")];

/// Others worth a word.
const KNOWN: [(u32, &str); 20] = [
    (0x81_2620, "the tick"),
    (0x21B_6CA0, "the update"),
    (0x542_67A0, "calls the systems"),
    (0x67_B770, "the world's join"),
    (0x509_8940, "waits for a graph of jobs"),
    (0x5D_F600, "waits for one job of a graph"),
    (0x7B_5A90, "a join behind the systems"),
    (0x6C_5390, "a join behind the systems"),
    (0x23C_F6A0, "hands the frame to the render thread"),
    (0x4B40, "the engine's lock"),
    (0x5_69F0, "waits for the render thread"),
    (0x3D9_7300, "the sync"),
    (0x258_DB70, "runs a node of a graph itself"),
    (0x257_0310, "a piece of a batch"),
    (0x4EA_A040, "a node of a graph as a job"),
    (0x6_3CD0, "runs the nodes of a graph"),
    (0x256_FA70, "a task with children"),
    (0x537_F810, "the sound mixer"),
    (0x520_7C00, "the sound mixer"),
    (0x526_8630, "the sound mixer"),
];

/// What is known of the title's function at `rva`.
fn about(rva: u32) -> Option<String> {
    if let Some((_, what)) = KNOWN.iter().find(|known| known.0 == rva) {
        return Some((*what).into());
    }
    let at = SYSTEMS.iter().position(|system| system.0 == rva)?;
    // (Two of the functions are there for more than one system.)
    if SYSTEMS[at + 1..].iter().any(|system| system.0 == rva) {
        return Some("several systems".into());
    }
    let (pass, number) = if at < FIRST_PASS { (1, at + 1) } else { (2, at + 1 - FIRST_PASS) };
    let name = NAMES.iter().find(|name| name.0 == rva).map_or_else(|| format!("name {:08x}", SYSTEMS[at].1), |name| name.1.into());
    Some(format!("system {pass}.{number}, {name}"))
}

/// Where in memory all that is.
#[derive(Clone)]
struct Places {
    title: Range<u64>,
    tick: Range<u64>,
    hand_over: Range<u64>,
    worker: Range<u64>,
    job: Range<u64>,
    stamps: [usize; 2],
    /// Functions that only run somebody else's as a job, and those of the sound mixer's worker.
    runners: [u64; 3],
    mixer: [u64; 3],
}

impl Places {
    fn of(base: usize, bytes: usize) -> Places {
        let at = |range: Range<u64>| base as u64 + range.start..base as u64 + range.end;
        Places {
            title: at(0..bytes as u64),
            tick: at(TICK),
            hand_over: at(HAND_OVER),
            worker: at(WORKER),
            job: at(JOB),
            stamps: STAMPS.map(|rva| base + rva),
            runners: RUNNERS.map(|rva| base as u64 + rva),
            mixer: MIXER.map(|rva| base as u64 + rva),
        }
    }

    /// What a job is there to run: the function below the innermost of those that only run somebody else's, and without one the job's own first.
    /// `job`: its functions, the outermost first.
    fn body(&self, job: &[u64]) -> u64 {
        match job.iter().rposition(|function| self.runners.contains(function)) {
            Some(at) => job.get(at + 1).copied().unwrap_or(job[at]),
            None => job.first().copied().unwrap_or(0),
        }
    }

    fn stamps(&self) -> [u64; 2] {
        // SAFETY: two aligned words of the title's data, which is there as long as the process.
        self.stamps.map(|at| unsafe { AtomicU64::from_ptr(at as *mut u64) }.load(Relaxed))
    }
}

// ---- The start ---------------------------------------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq)]
struct Asked {
    file: PathBuf,
    every: Duration,
}

/// What the two variables ask for (none: nothing), and what is wrong with the second.
fn asked(file: Option<&OsStr>, every: Option<&str>) -> (Option<Asked>, Option<String>) {
    let file = file.filter(|file| !file.is_empty() && !["0", "off"].iter().any(|off| file.eq_ignore_ascii_case(off)));
    let every = every.map(str::trim).filter(|every| !every.is_empty());
    let Some(file) = file else {
        return (None, every.map(|_| format!("{EVERY} does nothing without {FILE}=<file>")));
    };
    let (us, wrong) = match every.map(|every| (every, every.parse::<u64>())) {
        None => (EVERY_US, None),
        Some((_, Ok(us))) if (EVERY_FROM..=EVERY_TO).contains(&us) => (us, None),
        Some((said, Ok(us))) => {
            let us = us.clamp(EVERY_FROM, EVERY_TO);
            (us, Some(format!("{EVERY}={said} is not in {EVERY_FROM} to {EVERY_TO}: {us}")))
        }
        Some((said, Err(_))) => (EVERY_US, Some(format!("{EVERY}={said} is no number: {EVERY_US}"))),
    };
    (Some(Asked { file: file.into(), every: Duration::from_micros(us) }), wrong)
}

/// Starts it, if it is asked for. (Without the variables this is all there ever is of it.)
///
/// # Safety
/// The program of this build is mapped at `base`, `bytes` long, and nothing of it runs yet.
pub(super) unsafe fn start(base: usize, bytes: usize) {
    let (asked, wrong) = asked(std::env::var_os(FILE).as_deref(), std::env::var(EVERY).ok().as_deref());
    if let Some(wrong) = wrong {
        tracing::warn!("update profile: {wrong}");
    }
    let Some(asked) = asked else { return };
    // SAFETY: by contract.
    let started = unsafe { title_code::compare(base, &SITES.each_ref()) }.and_then(|()| begin(Places::of(base, bytes), asked));
    if let Err(why) = started {
        tracing::warn!("update profile: left out: {why}");
    }
}

fn begin(places: Places, asked: Asked) -> Result<(), String> {
    // (The folder the process is in may be another one later.)
    let file = std::path::absolute(&asked.file).map_err(|e| format!("{}: {e}", asked.file.display()))?;
    let mut sampler = Sampler::new(places, file.clone(), asked.every);
    if !sampler.names.know_waits() {
        // (Every wait would count as work, and that is worse than no report.)
        return Err("the system's names of its waits cannot be read".into());
    }
    replace(&file, "Nothing yet: the world has not been drawn.\n").map_err(|e| format!("{}: {e}", file.display()))?;
    tracing::info!("update profile: a look at the update thread every {} us; {} is written every {} s", asked.every.as_micros(), file.display(), WRITTEN.as_secs());
    std::thread::Builder::new().name("pc-update-profile".into()).spawn(move || sampler.work()).map(drop).map_err(|e| format!("a thread: {e}"))
}

/// The file is the last whole report at any time, whenever the process ends.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    let mut new = file.as_os_str().to_owned();
    new.push(".new");
    std::fs::write(&new, text)?;
    std::fs::rename(&new, file)
}

// ---- Which function an address is in -----------------------------------------------------------------------------------------------------

/// Lines that are no function. (No code is ever at such an address.)
const CUT: u64 = 1;
const JOBS: u64 = 2;
const NO_JOB: u64 = 3;
const OUTSIDE: u64 = 4;

/// Of these it is worth to know what they export: the names of what a thread waits at and calls.
const SYSTEM: [&str; 4] = ["ntdll.dll", "kernelbase.dll", "kernel32.dll", "win32u.dll"];
/// The kernel's calls that wait.
const WAITS: [&str; 4] = ["NtWait", "NtDelayExecution", "NtSignalAndWait", "NtYieldExecution"];
/// How far back the beginning of a function without unwind data is looked for.
const LEAF: u64 = 0x4000;

struct Module {
    at: Range<u64>,
    name: String,
    /// By address.
    exports: Vec<(u32, String)>,
    /// The title's or ours, whose functions begin at sixteen, behind others or `int3`.
    padded: bool,
}

impl Module {
    /// The last export at or before an address.
    fn export(&self, pc: u64) -> Option<&(u32, String)> {
        let rva = (pc - self.at.start) as u32;
        self.exports[..self.exports.partition_point(|export| export.0 <= rva)].last()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Met {
    function: u64,
    /// It is a call of the kernel's that waits.
    waits: bool,
}

struct Names {
    title: u64,
    modules: Vec<Module>,
    met: HashMap<u64, Met>,
}

impl Names {
    fn new(title: Range<u64>) -> Names {
        let program = Module { at: title.clone(), name: crate::title::PROGRAM.into(), exports: Vec::new(), padded: true };
        Names { title: title.start, modules: vec![program], met: HashMap::new() }
    }

    fn module(&mut self, pc: u64) -> Option<&Module> {
        let known = self.modules.iter().position(|module| module.at.contains(&pc));
        let at = match known {
            Some(at) => at,
            None => {
                self.modules.push(module_at(pc)?);
                self.modules.len() - 1
            }
        };
        Some(&self.modules[at])
    }

    /// Whether a thread that waits can be told from one that works.
    fn know_waits(&mut self) -> bool {
        // SAFETY: a module that is always there; no reference is taken.
        let ntdll = unsafe { GetModuleHandleW(windows_sys::w!("ntdll.dll")) } as u64;
        self.module(ntdll).is_some_and(|ntdll| ntdll.exports.iter().any(|export| export.1 == "NtWaitForSingleObject"))
    }

    /// The function an address is in.
    fn met(&mut self, pc: u64) -> Met {
        if let Some(&met) = self.met.get(&pc) {
            return met;
        }
        let met = self.look_up(pc);
        if self.met.len() < MOST {
            self.met.insert(pc, met);
        }
        met
    }

    /// ... and that of a caller, by where it is returned to: the call may be the last thing in it.
    fn caller(&mut self, pc: u64) -> u64 {
        self.met(pc.saturating_sub(1)).function
    }

    fn look_up(&mut self, pc: u64) -> Met {
        let entry = Thread::function(pc);
        // (Stubs of detours are in no module. A page of them is one line.)
        let Some(module) = self.module(pc) else { return Met { function: pc & !0xFFF, waits: false } };
        let export = module.export(pc);
        let function = match export {
            _ if entry != pc => entry,
            _ if module.padded => leaf(pc, module.at.start + 0x1000),
            Some((rva, _)) => module.at.start + u64::from(*rva),
            None => pc,
        };
        // (The kernel's calls have unwind data in some versions of Windows and none in others. Either way each is an export from its beginning.)
        let waits = module.name.eq_ignore_ascii_case("ntdll.dll")
            && export.is_some_and(|(rva, name)| module.at.start + u64::from(*rva) == function && WAITS.iter().any(|wait| name.starts_with(wait)));
        Met { function, waits }
    }

    /// What the report calls a function. (Its module is known since it was met.)
    fn label(&self, key: u64) -> String {
        match key {
            CUT => return format!("(more than {DEPTH} deep: the callers are not known)"),
            JOBS => return "(it waits; the workers' jobs meanwhile)".into(),
            NO_JOB => return "(none of the workers has a job)".into(),
            OUTSIDE => return "(outside the tick)".into(),
            _ => {}
        }
        let Some(module) = self.modules.iter().find(|module| module.at.contains(&key)) else { return format!("{key:#x} (in no module)") };
        let rva = (key - module.at.start) as u32;
        if let Some((_, name)) = module.export(key).filter(|export| export.0 == rva) {
            return format!("{}!{name}", module.name);
        }
        let place = format!("{}+{rva:#x}", module.name);
        match about(rva).filter(|_| module.at.start == self.title) {
            Some(what) => format!("{place} [{what}]"),
            None => place,
        }
    }

    /// Where an address is in its module.
    fn rva(&self, pc: u64) -> u64 {
        self.modules.iter().find(|module| module.at.contains(&pc)).map_or(pc, |module| pc - module.at.start)
    }
}

/// The beginning of a function without unwind data, which calls nobody and keeps nothing: the last place at sixteen behind an `int3` or behind the end
/// of a function that has some. Itself if there is none near.
fn leaf(pc: u64, low: u64) -> u64 {
    let mut at = pc & !15;
    while at > low && pc - at < LEAF {
        // SAFETY: code of the module `pc` is in, behind its headers.
        if unsafe { ((at - 1) as *const u8).read() } == 0xCC || Thread::function(at - 1) != at - 1 {
            return at;
        }
        at -= 16;
    }
    pc
}

fn module_at(pc: u64) -> Option<Module> {
    let mut handle = std::ptr::null_mut();
    let mut path = [0u16; 1024];
    // SAFETY: looks up the module an address is in, without a reference, and its file; the buffer's length is passed.
    let length = unsafe {
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, pc as *const u16, &mut handle) == 0 {
            return None;
        }
        GetModuleFileNameW(handle, path.as_mut_ptr(), path.len() as u32)
    };
    let base = handle as u64;
    // SAFETY: a mapped module's headers: where the second ones are, and in those how large it is.
    let bytes = unsafe { ((base + u64::from(((base + 0x3C) as *const u32).read_unaligned()) + 0x50) as *const u32).read_unaligned() };
    let path = PathBuf::from(String::from_utf16_lossy(&path[..length as usize]));
    let name = path.file_name().map_or_else(|| format!("{base:#x}"), |name| name.to_string_lossy().into_owned());
    let exports = if SYSTEM.iter().any(|system| name.eq_ignore_ascii_case(system)) { exports(&path) } else { Vec::new() };
    let padded = base == larp_loader::own_module() as u64;
    Some(Module { at: base..base + u64::from(bytes).max(1), name, exports, padded })
}

fn exports(file: &Path) -> Vec<(u32, String)> {
    let Some(info) = std::fs::read(file).ok().and_then(|file| larp_pe::ImageInfo::parse(&file).ok()) else { return Vec::new() };
    let mut exports: Vec<_> = info.exports.into_iter().filter_map(|export| Some((export.rva?, export.name?))).collect();
    // (Two names of one place: `Nt...` and `Zw...`. The first stays.)
    exports.sort();
    exports.dedup_by_key(|export| export.0);
    exports
}

// ---- What was seen -----------------------------------------------------------------------------------------------------------------------

/// What a look at the update thread met.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// It works itself.
    Works,
    /// It waits in its tick, and workers have jobs.
    Jobs,
    /// ... and all that have one wait themselves.
    Blocked,
    /// ... and none has one.
    Nobody,
    /// It waits for the render thread.
    HandOver,
    Outside,
}

const KINDS: [(Kind, &str); 6] = [
    (Kind::Works, "the update thread works itself"),
    (Kind::Jobs, "it waits, and workers have jobs"),
    (Kind::Blocked, "it waits, and every job there is waits too"),
    (Kind::Nobody, "it waits, and no worker has a job"),
    (Kind::HandOver, "it waits for the render thread"),
    (Kind::Outside, "outside the tick, our hold of it included"),
];

/// All ticks, the slow ones and the fast ones.
const ALL: usize = 0;
const SLOW: usize = 1;
const FAST: usize = 2;
type Times = [f64; 3];

/// A function called from the one that is its parent. `own`: the milliseconds in itself.
struct Node {
    key: u64,
    parent: u32,
    own: Times,
}

/// Part of a look: where, and how much of it. `body`: what the job is there to run ([`Places::body`]; nought: it is no job's).
struct Part {
    node: u32,
    pc: u64,
    weight: f64,
    kind: Kind,
    body: u64,
}

#[derive(Clone, Copy, Default)]
struct Sum {
    ticks: u64,
    ms: f64,
    /// ... of them for the render thread.
    handed: f64,
}

struct Profile {
    /// The first is nobody. Parents come before their children.
    nodes: Vec<Node>,
    below: HashMap<(u32, u64), u32>,
    /// The milliseconds at each address, by the function it is in.
    addresses: HashMap<(u64, u64), f64>,
    /// What the tick that goes on has so far, and whether it was looked at from its beginning.
    tick: Vec<Part>,
    whole: bool,
    /// How long the last ones took, without the wait for the render thread.
    recent: VecDeque<f64>,
    sums: [Sum; 3],
    kinds: [f64; KINDS.len()],
    /// How many looks the ticks that count had, and the tick that goes on has.
    looks: f64,
    looked: u32,
    left_out: u64,
    /// The time of the looks at the workers, that time by the jobs met that ran, and of it what had three or fewer.
    joins: f64,
    jobs: f64,
    few: f64,
    /// The milliseconds of each job's body.
    bodies: HashMap<u64, Times>,
    /// What ran beside the tick's waits and is none of their jobs (the sound mixer's), by the function its worker runs: of the tick that goes on, with
    /// the weight of the look, and the milliseconds of those that count.
    beside_now: Vec<(u64, f64)>,
    beside: HashMap<u64, Times>,
}

impl Profile {
    fn new() -> Profile {
        Profile {
            nodes: vec![Node { key: 0, parent: 0, own: [0.0; 3] }],
            below: HashMap::new(),
            addresses: HashMap::new(),
            tick: Vec::new(),
            whole: false,
            recent: VecDeque::with_capacity(COMPARED + 1),
            sums: [Sum::default(); 3],
            kinds: [0.0; KINDS.len()],
            looks: 0.0,
            looked: 0,
            left_out: 0,
            joins: 0.0,
            jobs: 0.0,
            few: 0.0,
            bodies: HashMap::new(),
            beside_now: Vec::new(),
            beside: HashMap::new(),
        }
    }

    /// A look, or a part of one: the functions from the outermost to the one `pc` is in. `weight`: the time it stands for, in any unit: a tick's
    /// milliseconds are shared out by it.
    fn seen(&mut self, kind: Kind, path: &[u64], pc: u64, weight: f64) {
        self.seen_of(kind, path, pc, weight, 0);
    }

    /// The same for a part that is a job's, with its `body`.
    fn seen_of(&mut self, kind: Kind, path: &[u64], pc: u64, weight: f64, body: u64) {
        let mut node = 0;
        for &key in path {
            node = match self.below.get(&(node, key)) {
                Some(&below) => below,
                None if self.nodes.len() >= MOST => break,
                None => {
                    let new = self.nodes.len() as u32;
                    self.nodes.push(Node { key, parent: node, own: [0.0; 3] });
                    self.below.insert((node, key), new);
                    new
                }
            };
        }
        self.tick.push(Part { node, pc, weight, kind, body });
    }

    /// While the update waited in its tick for a look of this `weight`, a worker ran `function`, which the tick does not wait for.
    fn seen_beside(&mut self, function: u64, weight: f64) {
        self.beside_now.push((function, weight));
    }

    /// The update waited in its tick for a look of this `weight`, and so many jobs ran.
    fn joined(&mut self, weight: f64, jobs: usize) {
        self.joins += weight;
        self.jobs += weight * jobs as f64;
        if jobs <= FEW {
            self.few += weight;
        }
    }

    /// The tick that goes on was not looked at for a while: it does not count.
    fn interrupted(&mut self) {
        self.tick.clear();
        self.beside_now.clear();
        self.looked = 0;
        self.whole = false;
    }

    /// The tick is over: it took `ms`, `handed` of them for the render thread.
    fn ends(&mut self, ms: f64, handed: f64) {
        let mut tick = std::mem::take(&mut self.tick);
        let mut beside = std::mem::take(&mut self.beside_now);
        let looked = std::mem::take(&mut self.looked);
        // What the looks stand for together: the tick's time is shared out by it.
        let weights: f64 = tick.iter().map(|part| part.weight).sum();
        // (The loading screen's hand their frames over too.)
        let of_play = tick.iter().any(|part| part.kind != Kind::Outside);
        if std::mem::replace(&mut self.whole, true) && of_play {
            if ms > 0.0 && ms <= BROKEN && weights > 0.0 {
                self.counts(&tick, &beside, weights, ms, handed);
                self.looks += f64::from(looked);
            } else {
                self.left_out += 1;
            }
        }
        tick.clear();
        beside.clear();
        (self.tick, self.beside_now) = (tick, beside);
    }

    fn counts(&mut self, tick: &[Part], beside: &[(u64, f64)], weights: f64, ms: f64, handed: f64) {
        let sets = [Some(ALL), self.compared(ms - handed)];
        let sets = || sets.into_iter().flatten();
        for part in tick {
            let time = ms * part.weight / weights;
            let node = &mut self.nodes[part.node as usize];
            sets().for_each(|set| node.own[set] += time);
            let at = (node.key, part.pc);
            if self.addresses.len() < MOST || self.addresses.contains_key(&at) {
                *self.addresses.entry(at).or_default() += time;
            }
            self.kinds[part.kind as usize] += time;
            if part.body != 0 && (self.bodies.len() < MOST || self.bodies.contains_key(&part.body)) {
                let body = self.bodies.entry(part.body).or_default();
                sets().for_each(|set| body[set] += time);
            }
        }
        for &(function, weight) in beside {
            let time = self.beside.entry(function).or_default();
            sets().for_each(|set| time[set] += ms * weight / weights);
        }
        for set in sets() {
            let sum = &mut self.sums[set];
            *sum = Sum { ticks: sum.ticks + 1, ms: sum.ms + ms, handed: sum.handed + handed };
        }
    }

    /// Whether a tick of so many milliseconds is one of the slowest quarter of the last ones, or of the fastest.
    fn compared(&mut self, ms: f64) -> Option<usize> {
        let set = (self.recent.len() == COMPARED).then(|| {
            let mut sorted: Vec<f64> = self.recent.iter().copied().collect();
            sorted.sort_by(f64::total_cmp);
            let (fast, slow) = (sorted[COMPARED / 4], sorted[COMPARED * 3 / 4]);
            if ms <= fast { Some(FAST) } else { (ms >= slow).then_some(SLOW) }
        });
        self.recent.push_back(ms);
        if self.recent.len() > COMPARED {
            self.recent.pop_front();
        }
        set.flatten()
    }

    /// The milliseconds a tick of each kind has.
    fn each(&self, times: Times) -> Times {
        std::array::from_fn(|set| times[set] / self.sums[set].ticks.max(1) as f64)
    }

    /// The time in each place of the tree and in all that is called from there.
    fn with_callees(&self) -> Vec<Times> {
        let mut all: Vec<Times> = self.nodes.iter().map(|node| node.own).collect();
        for at in (1..all.len()).rev() {
            let (own, parent) = (all[at], self.nodes[at].parent as usize);
            (0..3).for_each(|set| all[parent][set] += own[set]);
        }
        all
    }

    /// The same by function, wherever it was called from. (One that calls itself again counts once.)
    fn by_function(&self, times: impl Fn(usize) -> Times, once: bool) -> Vec<(u64, Times)> {
        let mut sums: HashMap<u64, Times> = HashMap::new();
        for (at, node) in self.nodes.iter().enumerate().skip(1) {
            if once && self.callers(at).any(|caller| self.nodes[caller].key == node.key) {
                continue;
            }
            let (sum, times) = (sums.entry(node.key).or_default(), times(at));
            (0..3).for_each(|set| sum[set] += times[set]);
        }
        sums.into_iter().map(|(key, times)| (key, self.each(times))).collect()
    }

    fn callers(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(at), |&at| (at != 0).then(|| self.nodes[at].parent as usize)).skip(1).filter(|&at| at != 0)
    }

    fn report(&self, how: &str, label: impl Fn(u64) -> String, rva: impl Fn(u64) -> u64) -> String {
        let mut text = format!("The title's update tick, by {how}.\n\n");
        let all = self.sums[ALL];
        if all.ticks == 0 {
            text += "Nothing yet: no whole tick of play was looked at.\n";
            return text;
        }
        let each = |sum: Sum| [sum.ms, sum.handed, sum.ms - sum.handed].map(|ms| ms / sum.ticks.max(1) as f64);
        for (set, what) in [(ALL, "All"), (SLOW, "The slowest quarter"), (FAST, "The fastest quarter")] {
            let [ms, handed, rest] = each(self.sums[set]);
            let _ = writeln!(text, "{what}: {} ticks of {ms:.2} ms, {handed:.2} for the render thread and {rest:.2} without.", self.sums[set].ticks);
        }
        let _ = writeln!(text, "{:.0} looks, one every {:.0} us; {} ticks left out.", self.looks, all.ms * 1000.0 / self.looks.max(1.0), self.left_out);
        text += "A look counts for the time since the look before it.\n\n";
        let whole = each(all)[0];
        for (kind, what) in KINDS {
            let ms = self.kinds[kind as usize] / all.ticks as f64;
            let _ = writeln!(text, "{ms:8.3} ms {:5.1} %  {what}", ms * 100.0 / whole);
        }
        let joins = if self.joins > 0.0 { self.joins } else { 1.0 };
        let _ = writeln!(
            text,
            "While it waits in its tick {:.1} jobs run on average, and {FEW} or fewer for {:.0} % of that time.",
            self.jobs / joins,
            self.few * 100.0 / joins
        );
        let mut beside: Vec<(u64, Times)> = self.beside.iter().map(|(&function, &times)| (function, self.each(times))).collect();
        if !beside.is_empty() {
            by(&mut beside, |times| times[ALL]);
            text += "\nBeside those waits, and no part of them: the tick waits for none of the sound mixer's jobs.\nms a tick      %  slow ms\n";
            for (function, times) in &beside {
                let _ = writeln!(text, "{} {}", row(*times, whole), label(*function));
            }
        }

        let times = self.with_callees();
        let mut own = self.by_function(|at| self.nodes[at].own, false);
        let mut called = self.by_function(|at| times[at], true);
        let hottest = self.hottest();
        let _ = writeln!(text, "\nThe {ROWS} functions with the most time of their own. (slow: how much more it is in a slow tick than in a fast one.)");
        text += "ms a tick      %  slow ms  the address with the most of it\n";
        by(&mut own, |times| times[ALL]);
        for (key, times) in own.iter().take(ROWS).filter(|row| row.1[ALL] > 0.0) {
            let (pc, ms) = hottest.get(key).copied().unwrap_or_default();
            // (What has no function has no address either.)
            let at = if *key > OUTSIDE { format!("{:3.0} % at +{:#x}", ms / all.ticks as f64 * 100.0 / times[ALL], rva(pc)) } else { "-".into() };
            let _ = writeln!(text, "{} {at:<20} {}", row(*times, whole), label(*key));
        }
        let _ = writeln!(text, "\nThe {ROWS} functions with the most time together with what they call.\nms a tick      %  slow ms");
        by(&mut called, |times| times[ALL]);
        for (key, times) in called.iter().take(ROWS).filter(|row| row.1[ALL] > 0.0) {
            let _ = writeln!(text, "{} {}", row(*times, whole), label(*key));
        }
        let mut bodies: Vec<(u64, Times)> = self.bodies.iter().map(|(&body, &times)| (body, self.each(times))).collect();
        if !bodies.is_empty() {
            let _ = writeln!(
                text,
                "\nThe {ROWS} job bodies, with what they call: what a piece of a batch, a node of a graph or a task with children is there to run (a job that is \
                 none of these is its own).\nms a tick      %  slow ms"
            );
            by(&mut bodies, |times| times[ALL]);
            for (body, times) in bodies.iter().take(ROWS).filter(|row| row.1[ALL] > 0.0) {
                let _ = writeln!(text, "{} {}", row(*times, whole), label(*body));
            }
        }
        let _ = writeln!(text, "\nThe {ROWS} functions that have the most more in a slow tick than in a fast one, with what they call.\nms a tick      %  slow ms");
        by(&mut called, |times| times[SLOW] - times[FAST]);
        for (key, times) in called.iter().take(ROWS).filter(|row| self.sums[SLOW].ticks > 0 && row.1[SLOW] > row.1[FAST]) {
            let _ = writeln!(text, "{} {}", row(*times, whole), label(*key));
        }
        let _ = writeln!(text, "\nWho calls whom, from {SHOWN} % on.\nms a tick      %  slow ms");
        let mut below = vec![Vec::new(); self.nodes.len()];
        for (at, node) in self.nodes.iter().enumerate().skip(1) {
            if self.each(times[at])[ALL] * 100.0 / whole >= SHOWN {
                below[node.parent as usize].push((at, self.each(times[at])));
            }
        }
        below.iter_mut().for_each(|below| by(below, |times| times[ALL]));
        // (The last one is the next.)
        let mut next: Vec<_> = below[0].iter().rev().map(|&(at, times)| (at, times, 0)).collect();
        while let Some((at, times, deep)) = next.pop() {
            let _ = writeln!(text, "{} {:deep$}{}", row(times, whole), "", label(self.nodes[at].key));
            next.extend(below[at].iter().rev().map(|&(at, times)| (at, times, deep + 2)));
        }
        text
    }

    /// The address of each function that has the most of its own time.
    fn hottest(&self) -> HashMap<u64, (u64, f64)> {
        let mut hottest: HashMap<u64, (u64, f64)> = HashMap::new();
        for (&(key, pc), &ms) in &self.addresses {
            let most = hottest.entry(key).or_default();
            if (ms, pc) > (most.1, most.0) {
                *most = (pc, ms);
            }
        }
        hottest
    }
}

/// The largest first.
fn by<K: Ord>(rows: &mut [(K, Times)], of: impl Fn(&Times) -> f64) {
    rows.sort_by(|a, b| of(&b.1).total_cmp(&of(&a.1)).then_with(|| a.0.cmp(&b.0)));
}

fn row(times: Times, whole: f64) -> String {
    format!("{:9.3} {:6.1} {:+8.3}", times[ALL], times[ALL] * 100.0 / whole, times[SLOW] - times[FAST])
}

// ---- The looks ---------------------------------------------------------------------------------------------------------------------------

struct Worker {
    thread: Thread,
    cycles: u64,
    sleeps: bool,
}

/// The threads that are looked at. (Each is held open, and let go with this.)
struct Found {
    update: Thread,
    workers: Vec<Worker>,
}

impl Found {
    /// Looks through all threads for the one that is in a tick, and for the workers.
    fn now(places: &Places) -> Option<Found> {
        // (One that is deep in a job may not be known at the first look.)
        const LOOKS: usize = 4;
        let threads = Thread::others();
        let (mut update, mut works, mut frames) = (None, vec![false; threads.len()], Vec::new());
        for look in 0..LOOKS {
            if look > 0 {
                std::thread::sleep(Duration::from_millis(3));
            }
            for (at, thread) in threads.iter().enumerate() {
                thread.stack(&mut frames);
                if frames.iter().any(|pc| places.tick.contains(pc)) {
                    update = Some(at);
                }
                works[at] |= frames.iter().any(|pc| places.worker.contains(pc));
            }
        }
        let update = update?;
        let mut found = (None, Vec::new());
        for (at, thread) in threads.into_iter().enumerate() {
            if at == update {
                found.0 = Some(thread);
            } else if works[at] {
                found.1.push(Worker { thread, cycles: 0, sleeps: false });
            }
        }
        Some(Found { update: found.0?, workers: found.1 })
    }
}

struct Sampler {
    places: Places,
    names: Names,
    profile: Profile,
    file: PathBuf,
    every: Duration,
    /// Where the pauses between looks get their lengths from.
    seed: u64,
    frames: Vec<u64>,
    /// The last look was in a tick.
    ticks: bool,
    /// How long looks at the update thread took, and how many there were.
    stops: (Duration, u32),
    refused: bool,
}

impl Sampler {
    fn new(places: Places, file: PathBuf, every: Duration) -> Sampler {
        let names = Names::new(places.title.clone());
        Sampler { places, names, profile: Profile::new(), file, every, seed: 0x9E37_79B9_7F4A_7C15, frames: Vec::new(), ticks: false, stops: (Duration::ZERO, 0), refused: false }
    }

    fn work(mut self) {
        // (It has to run just when everybody else does.)
        // SAFETY: this thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
        loop {
            let found = if crate::render::frames::world_drawn() { Found::now(&self.places) } else { None };
            let Some(found) = found else {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            };
            tracing::info!("update profile: the update thread is {} \"{}\", with {} workers", found.update.id(), found.update.name(), found.workers.len());
            self.follow(found, || true);
        }
    }

    /// Looks at these until the update thread ends, or `goes_on` says no.
    fn follow(&mut self, mut found: Found, mut goes_on: impl FnMut() -> bool) {
        let a_ms = clock();
        let (mut last, mut written, mut next) = (self.places.stamps(), Instant::now(), Instant::now());
        let mut looked = counter();
        self.profile.interrupted();
        while goes_on() {
            // The next look has its time however long this one took: looks at the workers take longer, and waits would be met too seldom.
            next += self.pause();
            let now = Instant::now();
            if next <= now {
                next = now + self.every / 2;
            }
            std::thread::sleep(next - now);
            let stamps = self.places.stamps();
            if stamps[1] != last[1] {
                let ms = |from: u64, to: u64| to.saturating_sub(from) as f64 / a_ms;
                self.profile.ends(ms(last[1], stamps[1]), ms(stamps[0], stamps[1]));
                last = stamps;
                if written.elapsed() >= WRITTEN {
                    self.write();
                    self.profile.interrupted();
                    (written, next) = (Instant::now(), Instant::now());
                }
            }
            let at = counter();
            let weight = stands_for(at, looked, last[1], a_ms);
            looked = at;
            if !self.look(&mut found, weight) {
                break;
            }
        }
        self.write();
    }

    /// Of the same length on average, but never in step with anything.
    fn pause(&mut self) -> Duration {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        let every = self.every.as_micros() as u64;
        Duration::from_micros(every * 3 / 4 + self.seed % (every / 2 + 1))
    }

    /// One look, which stands for so much time (`weight`, [`stands_for`]). Whether the update thread is still there.
    fn look(&mut self, found: &mut Found, weight: f64) -> bool {
        let began = Instant::now();
        found.update.stack(&mut self.frames);
        self.stops = (self.stops.0 + began.elapsed(), self.stops.1 + 1);
        let Some(&pc) = self.frames.first() else { return false };
        self.profile.looked += 1;
        let cut = self.frames.len() >= DEPTH;
        let tick = self.frames.iter().rposition(|pc| self.places.tick.contains(pc));
        // (Too deep to be seen in it: as at the last look.)
        self.ticks = tick.is_some() || cut && self.ticks;
        let waits = self.names.met(pc).waits;
        let hands = waits && self.frames.iter().any(|pc| self.places.hand_over.contains(pc));
        let mut path = match tick {
            Some(_) => Vec::new(),
            None if self.ticks => vec![self.places.tick.start, CUT],
            None if cut => vec![OUTSIDE, CUT],
            None => vec![OUTSIDE],
        };
        let outer = tick.map_or(self.frames.len(), |tick| tick + 1);
        let kind = match (self.ticks, waits, hands) {
            (false, ..) => Kind::Outside,
            (_, _, true) => Kind::HandOver,
            (_, false, _) => Kind::Works,
            _ => {
                // It waits. What of the title's asks for that is enough to know.
                let asks = self.frames[..outer].iter().position(|pc| self.places.title.contains(pc)).unwrap_or(0);
                self.called(&mut path, asks..outer);
                self.workers(&mut found.workers, path, pc, weight);
                return true;
            }
        };
        self.called(&mut path, 0..outer);
        self.profile.seen(kind, &path, pc, weight);
        true
    }

    /// Puts the functions of these frames behind `path`, the outermost first.
    fn called(&mut self, path: &mut Vec<u64>, frames: Range<usize>) {
        for at in frames.rev() {
            let pc = self.frames[at];
            path.push(if at == 0 { self.names.met(pc).function } else { self.names.caller(pc) });
        }
    }

    /// The update thread waits at the end of `path`: the look (`weight`) goes to the jobs that run, to those that wait if none does, and else to
    /// nobody. The sound mixer's worker is none of them: the tick does not wait for it.
    fn workers(&mut self, workers: &mut [Worker], mut path: Vec<u64>, pc: u64, weight: f64) {
        path.push(JOBS);
        let (mut runs, mut waits) = (Vec::new(), Vec::new());
        for worker in workers {
            let Some((job, pc)) = self.job(worker) else { continue };
            let waiting = self.names.met(pc).waits;
            match job.first() {
                Some(&root) if self.places.mixer.contains(&root) => {
                    if !waiting {
                        self.profile.seen_beside(root, weight);
                    }
                }
                _ if waiting => waits.push((job, pc)),
                _ => runs.push((job, pc)),
            }
        }
        self.profile.joined(weight, runs.len());
        let (kind, jobs) = if runs.is_empty() { (Kind::Blocked, waits) } else { (Kind::Jobs, runs) };
        if jobs.is_empty() {
            path.push(NO_JOB);
            self.profile.seen(Kind::Nobody, &path, pc, weight);
            return;
        }
        let (above, weight) = (path.len(), weight / jobs.len() as f64);
        for (job, pc) in jobs {
            path.truncate(above);
            let body = self.places.body(&job);
            path.extend(job);
            self.profile.seen_of(kind, &path, pc, weight, body);
        }
    }

    /// The functions of the job a worker has, and where in the last of them it is. None: it has none.
    fn job(&mut self, worker: &mut Worker) -> Option<(Vec<u64>, u64)> {
        if worker.sleeps && worker.thread.cycles().saturating_sub(worker.cycles) < WORKED {
            return None;
        }
        worker.thread.stack(&mut self.frames);
        worker.cycles = worker.thread.cycles();
        let called = self.frames.iter().rposition(|pc| self.places.job.contains(pc));
        let cut = called.is_none() && self.frames.len() >= DEPTH;
        let mut job = if cut { vec![CUT] } else { Vec::new() };
        // (Where there are no frames the thread has ended.)
        let frames = called.unwrap_or(if cut { self.frames.len() } else { 0 });
        worker.sleeps = frames == 0;
        self.called(&mut job, 0..frames);
        (frames > 0).then(|| (job, self.frames[0]))
    }

    fn write(&mut self) {
        let us = self.stops.0.as_secs_f64() * 1e6 / f64::from(self.stops.1.max(1));
        let how = format!("looks {} us apart, each of which stops a thread for {us:.0} us or less", self.every.as_micros());
        let text = self.profile.report(&how, |key| self.names.label(key), |pc| self.names.rva(pc));
        match replace(&self.file, &text) {
            Ok(()) => self.refused = false,
            // (It is tried again, and said once.)
            Err(e) if !std::mem::replace(&mut self.refused, true) => tracing::warn!("update profile: {}: {e}", self.file.display()),
            Err(_) => {}
        }
    }
}

/// How far the clock the title reads goes in a millisecond.
fn clock() -> f64 {
    let mut a_second = 0;
    // SAFETY: writes our own number; it does not fail.
    unsafe { QueryPerformanceFrequency(&mut a_second) };
    a_second.max(1) as f64 / 1000.0
}

/// What that clock says now.
fn counter() -> u64 {
    let mut now = 0;
    // SAFETY: writes our own number; it does not fail.
    unsafe { QueryPerformanceCounter(&mut now) };
    now as u64
}

/// The milliseconds a look at `at` stands for: those since the look `before` it, or since the tick `began` (its stamp) where that is later, for what was
/// before belongs to the tick before. Never nothing: every look counts.
fn stands_for(at: u64, before: u64, began: u64, a_ms: f64) -> f64 {
    // (A stamp that is later than the look: the tick ended between the two readings.)
    let from = if began <= at { before.max(began) } else { before };
    (at.saturating_sub(from) as f64 / a_ms).max(1e-6)
}

#[cfg(test)]
#[path = "update_profile/tests.rs"]
mod tests;
