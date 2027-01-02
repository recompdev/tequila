//! Everything compiled before play (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! What the driver makes of a pipeline is of use to that driver alone. So in a first start, with a new driver or with new programs, the game would
//! stand still at every first sight of something, for hours of play. As other games of the PC do, the start then has everything compiled that the
//! engine is known to create, and shows how far that is ([`waiting`]). Whoever does not want to wait goes on at once, and the next start goes on where
//! this one stopped.
//!
//! A process of its own does it ([`compile_everything`]), so that what the compiler takes and leaves behind is not the game's. It is this program once
//! more, from the same place: half of what is compiled Windows keeps for the program's path alone ([`driver`]), and says nowhere for what, so that is written
//! down here ([`Finished`]). The two processes share a [`Sheet`].
//!
//! Where there is no list of what the engine creates, what a program alone makes is compiled ([`alone`]): that is known from the pack.
//!
//! What is left when somebody would rather play goes on beside the game ([`beside_play`]), as in the classic version.
//!
//! Whether something is missing takes two seconds to find out. So once nothing is, that is written down with all it depends on ([`Ready`]).
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Deref;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D12::{ID3D12CommandQueue, ID3D12Device};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentThread, NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_SYNCHRONIZE, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, WaitForSingleObject,
};

use super::ahead::{OFTEN, Wanted, often};
#[cfg(test)]
use super::ahead::in_order;
use super::broken::{self, InHand};
use super::compiled::{self, NAMELESS, Name};
use super::desc::{Pipeline, Stage};
use super::driver::Place;
use super::filling::{self, Memory};
use super::finished::{self, Finished, Mark, repairs};
use super::pack::Pack;
use super::pipelines::{Missing, PairKey, Pipelines, Scan, pair_key};
use super::start::{Places, broken as known_broken, folder, kept, known};
use super::{card, created, driver, prepare_dedup, raw, raw_shadows, theirs, trial};
use crate::panels::waiting::{self, Wish};
use crate::system::ending::Bound;
use crate::system::{gone, roomy};

/// So many threads do it (1: all of the processor's but two), and then the process ends.
const COMPILES: &str = "LARP_PC_RENDER_COMPILE";
/// `0`: skip preparation, but still check the ready marker for Windows' cache.
const LOOKS: &str = "LARP_PC_RENDER_PREPARE";
/// How many threads go on beside the game with what was left ([`beside_play`]); `0`: none, the next start goes on.
const RESTS: &str = "LARP_PC_RENDER_REST";
/// For the process that compiles: handles of the sheet and of the game's process.
const SHARED: &str = "TEQUILA_SHARED";

/// Only the standalone compiler owns the extra tables and write buffers. In
/// particular, the game can be compiling beside play with the same environment.
const FAST: &str = "LARP_PC_PREPARE_FAST";
const LPT: &str = "LARP_PC_PREPARE_LPT";
/// `0`: one marker for each path of the program, as before: every change of the player's choices looks for what is missing again ([`Ready::choices`]).
const WARM: &str = "LARP_PC_WARM_OPT";
/// `0`: a preparation counts as whole without a look at whether Windows' file grew with it ([`Ready::conclude`]), as until 1.0.0.
const GROWTH: &str = "LARP_PC_PREPARE_GROWTH";

pub(super) fn fast() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says(FAST) && only_compiles().is_some())
}

fn lpt() -> bool {
    fast() && super::dlss_inputs::says(LPT)
}

/// Keep the original mutex in the game and for cold-compile comparisons.
pub(super) enum Access<T> {
    Exclusive(Mutex<T>),
    Shared(RwLock<T>),
}

impl<T> Access<T> {
    pub(super) fn new(value: T, concurrent: bool) -> Self {
        if concurrent { Self::Shared(RwLock::new(value)) } else { Self::Exclusive(Mutex::new(value)) }
    }

    pub(super) fn read<U>(&self, read: impl FnOnce(&T) -> U) -> U {
        match self {
            Self::Exclusive(m) => read(&lock(m)),
            Self::Shared(m) => read(&m.read().unwrap_or_else(PoisonError::into_inner)),
        }
    }

    pub(super) fn write<U>(&self, write: impl FnOnce(&mut T) -> U) -> U {
        match self {
            Self::Exclusive(m) => write(&mut lock(m)),
            Self::Shared(m) => write(&mut m.write().unwrap_or_else(PoisonError::into_inner)),
        }
    }
}

/// With less to do than this there is no window: it would be gone before anybody had read it. (See [`Far::work`]; here that is four seconds.)
const SEEN: u32 = 60_000;
/// Nor when it takes no longer than this. (On a slow drive it may take longer only to find out what is missing.)
const LONG: Duration = Duration::from_secs(6);
/// Until it says how much there is to do, the other process gives a sign of life within this time, or it is taken for one that hangs.
const SILENT: Duration = Duration::from_secs(120);
/// And later, while it has something to compile: so long without one more, and the driver does not come back from one. The game begins then, and what is
/// missing is compiled when it is wanted. (Tequila's number, and its switch: `LARP_STARTUP_STALL_S`, in seconds; 0: it waits for ever.)
const STANDS: Duration = Duration::from_secs(240);
/// What a pipeline costs whose programs the driver has just had, as [`Pipelines::work`] counts.
const AGAIN: u32 = 3;
/// And one of which the first half is kept: so many times less than the whole.
const REST: u32 = 6;
/// How often each process looks at what the other says, and how often the log says how far it is.
const LOOK: Duration = Duration::from_millis(50);
const SAID: Duration = Duration::from_secs(10);
/// How long the other process has to end what it has begun when nobody wants to wait any more. (A few pipelines take the driver seconds.)
const PATIENCE: Duration = Duration::from_secs(12);
/// How long a process that has said it is through, or was ended, has to be gone. One that hangs in the driver's part of the kernel never is, and nobody
/// can end it: the game does not wait for that.
const LEAVES: Duration = Duration::from_secs(5);
/// With this the process that compiles ends itself when the driver does not come back (`STATUS_IO_TIMEOUT`). It is one of Windows' own for errors, so
/// whoever started it takes it for one that crashed, and what was in hand is made alone ([`super::broken`]).
const STOOD_STILL: u32 = 0xc000_00b5;
/// When the driver has refused so many for want of memory, and made none, it makes none of the others either. (Where all is well it refuses ten at the
/// most, for whatever reason.)
const REFUSED: u32 = 128;
/// With this the process that compiles ends itself then: the driver's own answer (`E_OUTOFMEMORY`). It is not taken for a crash, for the next process
/// would hear the same.
const REFUSES: u32 = 0x8007_000e;
/// How long the driver's own threads are waited for at the end.
const BETTERED: Duration = Duration::from_secs(30);
/// The same behind a pipeline that is made alone because it may be the one the driver crashes on.
const CALM: Duration = Duration::from_secs(5);
/// When so many could not be written, there is no room on the disk, and the rest would be compiled for nothing.
const LOST: u64 = 64;

// ---- Whether there is anything to do -----------------------------------------------------------------------------------------------------

/// What says that nothing is missing: for which card, driver and Direct3D, programs and lists that was so.
struct Ready {
    folder: PathBuf,
    /// One for each path the program is started from ([`Place`]).
    file: PathBuf,
    of: Name,
    /// What the list of what is kept has to begin with; none where nobody says.
    card: Option<[u8; compiled::HEAD]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReadyState {
    Missing,
    WithoutWindowsCache,
    WithWindowsCache,
}

/// Below this pipeline cache size, Windows' cache file ratio is too noisy to judge.
const MIN_CODE_FOR_CACHE_RATIO: u64 = 512 << 20;
/// Windows' file has at least this part of `pipelines.bin`, if it is whole ([`windows_cache_healthy`]).
const WHOLE_CACHE_PART: u64 = 32;

/// Whether Windows' D3DSCache file is large enough relative to `pipelines.bin` to trust it instead of keeping the driver's own cache active.
///
/// A whole one is small: after a complete preparation of 121,211 pipelines (driver 621.47) it had 342 MiB beside a `pipelines.bin` of 3,788, an eleventh,
/// and no draw waited for a pipeline with it. So only one with less than about a third of that counts as cut short here. One that shrank since the
/// pipelines were made is told by its own size ([`Place::current_bytes`]), and one that lost some of them by how long they take ([`super::finished`]).
fn windows_cache_healthy(place_bytes: u64, code_bytes: u64) -> bool {
    code_bytes < MIN_CODE_FOR_CACHE_RATIO || place_bytes >= code_bytes / WHOLE_CACHE_PART
}

impl Ready {
    /// (2 did not know which pipelines fade in a first start: [`super::ahead::in_order`]. 3 may have been said while Windows kept nothing:
    /// [`driver::without_its_own`]. 4 was said of a file of Windows' that had nothing in it: [`driver::probe_cache`].)
    const TAG: &[u8; 8] = b"HPCDONE5";

    /// `head`: names the card and what belongs to it ([`compiled::card`]). `files`: a file that is another one has another length or time.
    fn new(folder: &Path, program: &Path, head: &[u8], files: &[PathBuf]) -> Ready {
        let program = compiled::name(NAMELESS, program.to_string_lossy().to_lowercase().as_bytes());
        let of = files.iter().fold(compiled::name(NAMELESS, head), |of, file| {
            let is = std::fs::metadata(file).ok();
            let time = is.as_ref().and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos());
            compiled::name(compiled::name(of, &is.map_or(u64::MAX, |m| m.len()).to_le_bytes()), &time.to_le_bytes())
        });
        Ready { folder: folder.to_owned(), file: folder.join(format!("ready-{:016x}.bin", program as u64)), of, card: None }
    }

    /// The marker of these choices of the player's ([`seconds`]) alone. Else whoever changes one and changes it back has another process look through
    /// 114,000 pipelines at both starts, on all of the processor, to find that nothing is missing.
    ///
    /// Such a marker may be older than the files beside it, which another card or driver may have begun anew meanwhile. So the list has to be of `card`
    /// too. (Without `LARP_PC_WARM_OPT` there is one marker, and the last start's is the only one.)
    fn choices(self, seconds: &str, pack: &[u8], card: [u8; compiled::HEAD]) -> Ready {
        let stem = self.file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let choices = compiled::name(NAMELESS, seconds.as_bytes());
        let choices = if pack.is_empty() { choices } else { compiled::name(compiled::name(choices, &[0]), pack) } as u64;
        Ready { file: self.folder.join(format!("{stem}-{choices:016x}.bin")), card: Some(card), ..self }
    }

    /// How long the list of what is kept is now. Nought: it is of another card or driver.
    fn kept(&self) -> u64 {
        let list = self.folder.join(compiled::LIST);
        if let Some(card) = &self.card {
            let mut head = [0; compiled::HEAD];
            let read = std::fs::File::open(&list).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head));
            if read.is_err() || head != *card {
                return 0;
            }
        }
        std::fs::metadata(list).map_or(0, |m| m.len())
    }

    fn code_bytes(&self) -> u64 {
        std::fs::metadata(self.folder.join(compiled::CODE)).map_or(0, |m| m.len())
    }

    /// How long the list was then, and where Windows kept its half (without a name: nowhere).
    fn parse(have: &[u8]) -> Option<(u64, Place)> {
        let (numbers, name) = have.split_first_chunk::<24>()?;
        let [len, made, bytes] = numbers.as_chunks::<8>().0 else { return None };
        let [len, made, bytes] = [*len, *made, *bytes].map(u64::from_le_bytes);
        Some((len, Place { name: String::from_utf8_lossy(name).into_owned(), made, bytes }))
    }

    /// How long the list was then, and where Windows kept its half (without a name: nowhere).
    fn said(&self) -> Option<(u64, Place)> {
        let have = std::fs::read(&self.file).unwrap_or_default();
        let have = have.strip_prefix(Self::TAG).and_then(|have| have.strip_prefix(&self.of.to_le_bytes()))?;
        Self::parse(have)
    }

    /// Whether what a marker says of the files is so still. `have`: what stands behind its name.
    fn holds(&self, have: &[u8]) -> ReadyState {
        let Some((len, place)) = Self::parse(have) else { return ReadyState::Missing };
        if len == 0 || self.kept() < len {
            return ReadyState::Missing;
        }
        if place.name.is_empty() {
            return ReadyState::WithoutWindowsCache;
        }
        match place.current_bytes() {
            None => ReadyState::Missing,
            Some(live_bytes) if !windows_cache_healthy(live_bytes, self.code_bytes()) => {
                tracing::warn!(
                    "PC renderer: Windows D3DSCache is only {} MiB for a {} MiB pipeline cache; keeping the driver's own shader cache active",
                    live_bytes >> 20,
                    self.code_bytes() >> 20
                );
                ReadyState::WithoutWindowsCache
            }
            Some(_) => ReadyState::WithWindowsCache,
        }
    }

    /// (Somebody may have deleted what is kept: then the list is shorter than it was, or Windows' file is another one.)
    fn check(&self) -> ReadyState {
        let have = std::fs::read(&self.file).unwrap_or_default();
        match have.strip_prefix(Self::TAG).and_then(|have| have.strip_prefix(&self.of.to_le_bytes())) {
            Some(have) => self.holds(have),
            None => ReadyState::Missing,
        }
    }

    /// `place`: where Windows keeps its half, if that is known.
    fn say(&self, place: Option<&Place>) -> std::io::Result<()> {
        let (name, made, bytes) = place.map_or(("", 0, 0), |p| (&*p.name, p.made, p.bytes));
        let numbers = [self.kept(), made, bytes].map(u64::to_le_bytes).concat();
        std::fs::write(&self.file, [&Self::TAG[..], &self.of.to_le_bytes(), &numbers, name.as_bytes()].concat())
    }

    /// Whether Windows' file can have what was compiled. `whole`: that is everything, so it has its part beside `pipelines.bin` too. (Where nobody can say,
    /// it is taken for good.)
    fn bears_out(&self, mark: &Mark, place: &Place, whole: bool) -> bool {
        mark.bears_out(place.bytes).is_none_or(|has| has && (!whole || windows_cache_healthy(place.bytes, self.code_bytes())))
    }

    /// Behind a preparation: says that nothing is missing if it was `whole`, but not of a file of Windows' that did not grow with it. Then the next start
    /// makes it all once more, and if that does not help either, Windows keeps nothing here and the driver's own file is what there is. `place`: as it
    /// is now that the process that compiled has ended. Whether Windows' file is to be relied on.
    fn conclude(&self, head: &[u8; compiled::HEAD], place: Option<&Place>, whole: bool) -> bool {
        let say = |place| {
            if whole && let Err(why) = self.say(place) {
                tracing::warn!("PC renderer: {}: {why}; the next start looks again", self.folder.display());
            }
        };
        let Some(place) = place else {
            say(None);
            return false;
        };
        let mark = Mark::new(&self.folder, head, place);
        if self.bears_out(&mark, place, whole) {
            if whole {
                mark.grown();
            }
            say(Some(place));
            return true;
        }
        let kib = place.bytes >> 10;
        match mark.ungrown() {
            Ok(true) => tracing::warn!("PC renderer: Windows' shader cache has only {kib} KiB after the pipelines were compiled: that does not count as finished, and the next start makes it once more ({GROWTH}=0: not looked at)"),
            Ok(false) => {
                tracing::warn!("PC renderer: Windows' shader cache has only {kib} KiB, as after the last time the pipelines were compiled: Windows keeps nothing here, and the driver's own shader cache is used");
                say(None);
            }
            Err(why) => tracing::warn!(%why, "PC renderer: Windows' shader cache has only {kib} KiB after the pipelines were compiled, and that could not be written down; the next start looks again"),
        }
        false
    }

    /// (Those of other choices go too if what they say of the files is not so any more: what is compiled now makes the list as long as it was, but has
    /// only what these choices want. The one marker without `LARP_PC_WARM_OPT` as well, for whoever goes back to that.)
    fn no_longer(&self) {
        let _ = std::fs::remove_file(&self.file);
        if self.card.is_none() {
            return;
        }
        let stem = self.file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let Some((program, _)) = stem.rsplit_once('-') else { return };
        for file in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let ours = file.file_name().to_str().is_some_and(|name| name.strip_prefix(program).is_some_and(|rest| rest == ".bin" || rest.starts_with('-') && rest.ends_with(".bin")));
            let holds = |have: Vec<u8>| have.get(Self::TAG.len() + size_of::<Name>()..).is_some_and(|have| self.holds(have) != ReadyState::Missing);
            if ours && !std::fs::read(file.path()).is_ok_and(holds) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// For a start the player asked for in the menu: `look`: whether everything is there is looked at again; `clear`: and nothing of what was compiled
/// for this card stays.
pub(crate) const ANEW: &str = "LARP_PC_RENDER_AGAIN";

/// Does what [`ANEW`] says, once: the starts after this one have it no more. Nobody else is at the files yet.
pub(crate) fn begins_again(places: &Places) {
    let Ok(what) = std::env::var(ANEW) else { return };
    // SAFETY: the start's thread; nobody of ours reads the environment beside it yet.
    unsafe { std::env::remove_var(ANEW) };
    let (Some(folder), what @ ("look" | "clear")) = (folder(places), what.trim()) else { return };
    match gone_from(&folder, what == "clear") {
        Ok(n) => tracing::info!("PC renderer: the player wants the pipelines looked at again ({what}): {n} files are gone from {}", folder.display()),
        Err(why) => tracing::warn!("PC renderer: {}: {why}; what is kept stays", folder.display()),
    }
}

/// Removes what says that nothing is missing, and with `all` what was compiled, the names of what is finished and of what the driver crashes on. The lists
/// of what to compile stay.
pub(super) fn gone_from(folder: &Path, all: bool) -> std::io::Result<usize> {
    // What says that nothing is missing goes first, then the list: if a removal fails half way, neither is left beside less than it tells of.
    let turn = |name: &str| {
        let numbered = |of: &str| name.starts_with(of) && name.ends_with(".bin");
        match name {
            // (Whoever has it looked at again may have Windows' half repaired again, too: [`super::finished::Mark`].)
            _ if numbered("ready-") || numbered("repaired-") || numbered("ungrown-") => Some(0),
            compiled::LIST if all => Some(1),
            _ if all && (name == compiled::CODE || name == broken::FILE || numbered("finished-") || numbered("stale-")) => Some(2),
            _ => None,
        }
    };
    let mut files: Vec<_> = std::fs::read_dir(folder)?.flatten().filter_map(|f| Some((turn(f.file_name().to_str()?)?, f.path()))).collect();
    files.sort();
    for (_, file) in &files {
        std::fs::remove_file(file)?;
    }
    Ok(files.len())
}

/// How many threads compile before play; nought: all but two.
static THREADS: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_threads(n: u32) {
    THREADS.store(n, Relaxed);
}

// ---- What the two processes tell each other ----------------------------------------------------------------------------------------------

/// How far it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Far {
    /// So many of those the engine creates have been looked at, to find out what is missing.
    looked: u32,
    /// So many pipelines have to be compiled, and so many of them are.
    missing: u32,
    made: u32,
    /// The same by what they cost ([`Pipelines::work`]): half of them take the driver a few seconds, and one alone may take it fifteen.
    work: u32,
    done: u32,
    /// Compute work and its own progress. Graphics can finish while the last compute jobs are in flight.
    early: u32,
    early_done: u32,
    /// How many compute jobs are still outstanding.
    first: u32,
}

/// The compute programs go first, and a player who does not want to wait for the rest waits for them: the engine wants them one after the other while it
/// enters the world, and stands still for each.
fn first(of: &Pipeline) -> bool {
    of.compute.is_some()
}

impl Far {
    /// Whether the game can begin before the rest is done.
    fn enough(&self) -> bool {
        self.missing > 0 && self.first == 0
    }

    /// What a player sees who does not want to wait for all of it: only what comes first.
    fn early(self) -> Far {
        Far { work: self.early, done: self.early_done, ..self }
    }
}

/// (Noughts at first.)
/// Kept layout-compatible with `apps/larp/src/native/prepare.rs`: `far[0..7]`, `stop`, `whole`, `len`, `text` stay at exact offsets `0/28/32/36/40`,
/// with `early_done` tucked in the final 4 bytes so `size_of::<Sheet>() == 40 + (16 << 10)`.
#[repr(C)]
struct Sheet {
    /// `[looked, missing, made, work, done, early, first]`.
    far: [AtomicU32; 7],
    /// The game wants to begin now.
    stop: AtomicU32,
    /// Everything is kept that can be.
    whole: AtomicU32,
    /// The files the driver and Windows keep something of it in: so many bytes, a line for each.
    len: AtomicU32,
    text: [AtomicU8; (16 << 10) - 4],
    /// Compute work finished so far (`Far::early_done`), kept at the tail of `text` to preserve the cross-process `Sheet` ABI.
    early_done: AtomicU32,
    /// So many pipelines were found that the driver's compiler crashes on, by all processes that had this sheet.
    listed: AtomicU32,
    /// What each thread compiles. It is read by the next process when this one crashed.
    hand: InHand,
}
/// (`apps/larp` has the same number.)
const _: () = assert!(size_of::<Sheet>() == 31_792);

const _: () = assert!(
    std::mem::offset_of!(Sheet, stop) == 28
        && std::mem::offset_of!(Sheet, whole) == 32
        && std::mem::offset_of!(Sheet, len) == 36
        && std::mem::offset_of!(Sheet, text) == 40
        && std::mem::offset_of!(Sheet, early_done) == 40 + (16 << 10) - 4
        && std::mem::offset_of!(Sheet, listed) == 40 + (16 << 10)
        && std::mem::size_of::<Sheet>() == 31_792
);

impl Sheet {
    fn is(&self, far: Far) {
        let Far { looked, missing, made, work, done, early, early_done, first } = far;
        self.early_done.store(early_done, Release);
        self.far.iter().zip([looked, missing, made, work, done, early, first]).for_each(|(to, n)| to.store(n, Release));
    }

    fn far(&self) -> Far {
        let [looked, missing, made, work, done, early, first] = std::array::from_fn(|i| self.far[i].load(Acquire));
        let early_done = self.early_done.load(Acquire);
        Far { looked, missing, made, work, done, early, early_done, first }
    }

    /// (As many of them as there is room for.)
    fn write(&self, names: &[String]) {
        let mut len = 0;
        for name in names.iter().map(|n| format!("{n}\n")) {
            let Some(room) = self.text.get(len..len + name.len()) else { break };
            room.iter().zip(name.bytes()).for_each(|(to, byte)| to.store(byte, Relaxed));
            len += name.len();
        }
        self.len.store(len as u32, Release);
    }

    fn names(&self) -> Vec<String> {
        let len = (self.len.load(Acquire) as usize).min(self.text.len());
        let text: Vec<u8> = self.text[..len].iter().map(|b| b.load(Relaxed)).collect();
        String::from_utf8_lossy(&text).lines().map(str::to_owned).collect()
    }
}

/// A handle that goes with its owner.
struct Owned(HANDLE);
// SAFETY: a number for something of Windows' that any thread may use.
unsafe impl Send for Owned {}
// SAFETY: as above.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Owned {
    /// Its number, for a process that inherits it.
    fn number(&self) -> usize {
        self.0.0 as usize
    }
}

/// The sheet in this process, for as long as this lives.
struct Shared {
    memory: Owned,
    at: *const Sheet,
}
// SAFETY: a view of memory that is all atomics.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Shared {
    /// A new one. A process started from here on can have it, too.
    fn new() -> Result<Shared, String> {
        let inherited = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
        // SAFETY: a plain creation: memory without a file or a name.
        let memory = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&inherited), PAGE_READWRITE, 0, size_of::<Sheet>() as u32, None) };
        Self::of(Owned(memory.map_err(|e| format!("memory for two processes: {e}"))?))
    }

    fn of(memory: Owned) -> Result<Shared, String> {
        // SAFETY: a view of all of it.
        let at = unsafe { MapViewOfFile(memory.0, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, size_of::<Sheet>()) }.Value;
        if at.is_null() {
            return Err(format!("memory of two processes: {}", windows::core::Error::from_thread()));
        }
        Ok(Shared { memory, at: at.cast() })
    }
}

impl Deref for Shared {
    type Target = Sheet;

    fn deref(&self) -> &Sheet {
        // SAFETY: a view as large as a sheet, there as long as this; whatever its bytes are, they are one.
        unsafe { &*self.at }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the view made in `of`, once.
        let _ = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at.cast_mut().cast() }) };
    }
}

// ---- The game's side ---------------------------------------------------------------------------------------------------------------------

/// Before the game begins: has everything compiled that is missing for this card, its driver and these programs. Whatever comes of it, the game can
/// begin behind this; what is not kept is compiled when it is first drawn with. Also reports whether Windows has a verified cache for this program.
pub(super) fn before_play(device: &ID3D12Device, places: &Places) -> (Came, bool) {
    let Some(folder) = folder(places) else { return (Came::Unknown, false) };
    // (Why there is no card to name is said where what is kept is opened.)
    let Ok(head) = compiled::card(device) else { return (Came::Unknown, false) };
    let Ok(program) = std::env::current_exe() else { return (Came::Unknown, false) };
    let (seconds, pack) = (seconds(), super::meshtrim::pack_named());
    // (Before what it goes by is put together: programs that crashed in an earlier run have others in their place, which may not be compiled yet.)
    theirs::crashed_on(&broken::Broken::open(&folder, &head));
    let mut ready = Ready::new(&folder, &program, &goes_by(&head, &seconds, super::list_bias::on(device), pack), &depends(places));
    if super::dlss_inputs::says(WARM) {
        ready = ready.choices(&seconds, pack, head);
    }
    let state = ready.check();
    if std::env::var(LOOKS).is_ok_and(|v| v.trim() == "0") {
        return (Came::Unknown, state == ReadyState::WithWindowsCache);
    }
    match state {
        ReadyState::WithWindowsCache => {
            let mark = ready.said().map(|(_, place)| Mark::new(&folder, &head, &place));
            if !(repairs() && mark.as_ref().is_some_and(Mark::is_stale) && roomy(&folder)) {
                mark.into_iter().for_each(finished::watch);
                return (Came::Whole, true);
            }
            tracing::info!("PC renderer: the last run found that the driver shader cache had dropped precompiled entries: what is missing is rebuilt before play");
        }
        ReadyState::WithoutWindowsCache => return (Came::Whole, false),
        ReadyState::Missing => {}
    }
    if !roomy(&folder) {
        tracing::warn!("PC renderer: whether pipelines are missing is not looked at: there is too little room for them in {}", folder.display());
        return (Came::Unknown, false);
    }
    ready.no_longer();
    let (began, mut speed) = (Instant::now(), Speed::default());
    let (mut tried, mut shown, mut said, mut last) = (false, false, false, Far::default());
    let mut hastens = false;
    let mut look = |far: Far| {
        last = far;
        if !tried && (far.work >= SEEN || began.elapsed() >= LONG) {
            tried = true;
            shown = waiting::open();
        }
        if !said && far.missing > 0 {
            said = true;
            let n = far.missing;
            tracing::info!("PC renderer: {n} of the engine's pipelines are not finished for this driver, these programs and this place: that is done before play");
        }
        if !shown {
            return true;
        }
        let wish = waiting::wish();
        let shows = if wish == Wish::GoOn { far.early() } else { far };
        waiting::at(shows.done as f32 / shows.work.max(1) as f32, speed.left(Instant::now(), shows));
        // (What the other process has begun may take some more seconds.)
        match wish {
            Wish::Wait => {}
            Wish::GoOn if far.enough() => waiting::begins(),
            Wish::GoOn => {
                waiting::hastens();
                if !std::mem::replace(&mut hastens, true) {
                    tracing::info!("PC renderer: the player wants to play now: the game begins once its compute programs are compiled ({} are not yet)", far.first);
                }
            }
            Wish::End => waiting::over(),
        }
        wish == Wish::Wait || wish == Wish::GoOn && !far.enough()
    };
    let mut other = Command::new(&program);
    // (`1` is what the other process calls all but two.)
    let threads = match THREADS.load(Relaxed) {
        0 => "1".to_owned(),
        1 => "one".to_owned(),
        n => n.to_string(),
    };
    // Use the device that actually passed the checks, including fallback from an
    // unsuitable preference. A child may enumerate the same cards in another order.
    // SAFETY: a plain query on the live renderer device.
    let id = card::luid(unsafe { device.GetAdapterLuid() });
    other.env(COMPILES, threads).env(card::ADAPTER_LUID, format!("{id:016x}"));
    other.env(SECONDS, seconds);
    let (light, chosen) = super::renewed::told();
    other.env(light, chosen);
    // (Each empties the file it writes to. With one for both, this process would write on in the middle of the other one's lines, and nobody who reads
    // along would see what became of the start.)
    if let Some(log) = std::env::var_os("LARP_LOG_FILE").and_then(|log| own_log(Path::new(&log))) {
        tracing::info!("PC renderer: whether pipelines are missing is looked at by another process (its log: {})", log.display());
        other.env("LARP_LOG_FILE", log);
    }
    let gated = super::dlss_inputs::says(GROWTH);
    let relies = |place: &Place, whole: bool| !gated || ready.bears_out(&Mark::new(&folder, &head, place), place, whole);
    let came = by_another(other, &mut look, &relies);
    let (Far { looked, missing, made, work, done, .. }, minutes) = (last, began.elapsed().as_secs_f64() / 60.0);
    let is = Came::of(&came, waiting::wish(), &last);
    let windows_cache = match &came {
        Ok((whole, Some(place))) => windows_cache_healthy(place.bytes, ready.code_bytes()) && relies(place, *whole),
        _ => false,
    };
    if gated && let Ok((false, place @ Some(_))) = &came {
        // (What is made already counts at the next start, and for whoever goes on beside the game.)
        ready.conclude(&head, place.as_ref(), false);
    }
    match came {
        Ok((true, place)) => {
            tracing::info!("PC renderer: everything is compiled before play: {missing} pipelines, {minutes:.1} minutes");
            let relied_on = if gated {
                ready.conclude(&head, place.as_ref(), true)
            } else {
                if let Err(why) = ready.say(place.as_ref()) {
                    tracing::warn!("PC renderer: {}: {why}; the next start looks again", folder.display());
                }
                true
            };
            if relied_on && let Some(place) = &place {
                finished::watch(Mark::new(&folder, &head, place));
            }
        }
        Ok(_) if missing == 0 => {
            tracing::info!("PC renderer: {looked} pipelines were looked at in {minutes:.1} minutes, and nobody waited for the rest; the next start looks again");
        }
        Ok(_) => {
            let part = f64::from(done) / f64::from(work.max(1)) * 100.0;
            tracing::info!(
                "PC renderer: {made} of {missing} pipelines ({part:.0} % of the work) are compiled before play, {minutes:.1} minutes; {} are left, and \
                 {}",
                missing - made,
                if is == Came::Left && rest_threads().is_some() { "that goes on beside the game" } else { "the next start goes on there" }
            );
        }
        Err(why) => tracing::warn!(why, "PC renderer: pipelines are not compiled before play"),
    }
    if shown && waiting::wish() == Wish::End {
        tracing::info!("the player closed the window before the game had begun");
        gone(0);
    }
    // (It goes when the game's own window is there.)
    waiting::begins();
    (is, windows_cache)
}

/// What came of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Came {
    /// Nothing is missing.
    Whole,
    /// The player did not want to wait for all of it.
    Left,
    /// Nobody looked, or it did not work.
    Unknown,
}

impl Came {
    /// `came`: of [`by_another`]. (Where that process failed, or stood still at what the game needs first, whatever it was would happen to the game.)
    fn of(came: &Result<(bool, Option<Place>), String>, wish: Wish, far: &Far) -> Came {
        match came {
            Ok((true, _)) => Came::Whole,
            Ok(_) if wish == Wish::GoOn && far.enough() => Came::Left,
            _ => Came::Unknown,
        }
    }
}

/// On how many threads the rest is compiled beside the game: on none unless somebody asks. (What it costs the game is not measured yet; the classic version
/// takes two. Its `LARP_IN_PLAY_WORKERS` counts here, too.)
fn rest_threads() -> Option<usize> {
    let asked = std::env::var(RESTS).ok().and_then(|v| v.trim().parse::<usize>().ok()).or_else(super::pipelines::ahead_asked);
    rest_on(asked, std::thread::available_parallelism().map_or(4, |n| n.get()))
}

fn rest_on(asked: Option<usize>, processors: usize) -> Option<usize> {
    asked.map(|n| n.min(processors)).filter(|&n| n != 0)
}

/// Whether the rest is compiled beside the game: when the player did not wait for it, or whenever somebody says on how many threads.
pub(super) fn has_rest(came: Came) -> bool {
    rest_threads().is_some() && (came == Came::Left || came == Came::Unknown && std::env::var_os(RESTS).is_some())
}

/// Goes on with what the step before play left, until nothing is missing or the game ends: behind the game's own threads, and only while nobody wants a
/// pipeline of the renderer's. `drawn`: what goes first ([`super::ahead::in_order`]). Nothing of it stays in memory: a draw has it from disk in no time.
pub(super) fn beside_play(device: &ID3D12Device, places: &Places, pack: &Pack, pipelines: &Pipelines, mut drawn: Vec<Wanted>) {
    let (Some(threads), Some(folder)) = (rest_threads(), folder(places)) else { return };
    // (What this start still compiles is what it needs first.)
    lets_go(pipelines);
    pipelines.finishes(finished(device, Some(&folder), false));
    drawn.extend(named_in(&seconds()));
    let began = Instant::now();
    let goes_on = AtomicBool::new(true);
    let looked = AtomicU32::new(0);
    let look = |far: Far| {
        // (Every ten seconds: a full disk is nobody's gain.)
        if looked.fetch_add(1, Relaxed) % 200 == 199 && !roomy(&folder) {
            goes_on.store(false, Relaxed);
        }
        far.missing == 0 || goes_on.load(Relaxed)
    };
    let minutes = || began.elapsed().as_secs_f64() / 60.0;
    match all(pipelines, pack, &known(places), drawn, threads, When::Beside, None, &HashMap::new(), &look) {
        Ok((said, true)) => tracing::info!("PC renderer: the rest is compiled beside the game, after {:.1} minutes: {said}", minutes()),
        Ok((said, false)) => tracing::info!("PC renderer: the rest is not compiled whole beside the game, after {:.1} minutes: {said}", minutes()),
        Err(why) => tracing::warn!(why, "PC renderer: the rest is not compiled beside the game"),
    }
}

/// Returns when nobody waits for a pipeline of the renderer's, and there is memory for the compiler.
fn lets_go(pipelines: &Pipelines) {
    const FOR_OTHERS: u64 = 3 << 30;
    while pipelines.busy() || super::limit::ordinary_left().is_some_and(|left| left < FOR_OTHERS) {
        std::thread::sleep(LOOK);
    }
}

/// When it is compiled.
#[derive(Clone, Copy, PartialEq, Eq)]
enum When {
    /// By a process of its own, while somebody waits.
    Before,
    /// By the game's.
    Beside,
}

impl When {
    /// Before each pipeline, on the thread that makes it.
    fn begins(self, pipelines: &Pipelines) {
        if self == When::Beside {
            // SAFETY: this thread's own priority.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            crate::engine::placement::behind(true);
            lets_go(pipelines);
        }
    }

    /// For the log: what it is called, and how often that says how far it is.
    fn says(self) -> (&'static str, Duration) {
        match self {
            When::Before => ("compiling before play", SAID),
            When::Beside => ("compiling beside the game", Duration::from_secs(300)),
        }
    }
}

/// Which compute programs the player's choices want in other forms than the engine's own, for the process that compiles: `hash:form,..`.
const SECONDS: &str = "LARP_PC_RENDER_SECONDS";

fn seconds() -> String {
    let all = if raw::wanted() { raw::forms() } else { Vec::new() };
    let all: Vec<String> = all.into_iter().chain(raw_shadows::wanted()).map(|(hash, form)| format!("{hash:016x}:{form}")).collect();
    all.join(",")
}

fn named_in(seconds: &str) -> impl Iterator<Item = Wanted> {
    seconds.split(',').filter_map(|one| {
        let (hash, form) = one.split_once(':')?;
        Some((Pipeline::compute(u64::from_str_radix(hash, 16).ok()?, form.parse().ok()?), false))
    })
}

/// What of this program and the player's choices a preparation goes by, besides the files ([`depends`]). A new version of Tequila has other programs of
/// its own and other lists: without those here it would take the last one's preparation for whole, and compile them in the middle of play.
/// `list_bias`: shadows are kept without their depth bias, under other names ([`super::list_bias`]). `pack`: packed mesh pairs ([`super::meshtrim::pack_named`]).
fn goes_by(head: &[u8], seconds: &str, list_bias: bool, pack: &[u8]) -> Vec<u8> {
    let (ours, renewed) = (super::pack::ours().to_le_bytes(), super::renewed::named().to_le_bytes());
    // (Pipelines with other samplers or packed mesh outputs have other names. Without the choice nothing is added: that preparation is whole already.)
    let aniso: &[u8] = if super::samplers::programs_finer() { b"static aniso 16" } else { b"" };
    let bias: &[u8] = if list_bias { b"list bias 1" } else { b"" };
    [head, OFTEN, created::MET, &ours, &renewed, seconds.as_bytes(), theirs::named().as_bytes(), aniso, bias, pack].concat()
}

/// What was met on other drives ([`created::met`]) and this pack has the programs of.
pub(super) fn met<'a>(pack: &'a Pack) -> impl Iterator<Item = &'a Pipeline> {
    created::met().iter().filter(|of| {
        let programs = [(of.compute, Stage::Compute), (of.mesh, Stage::Mesh), (of.vertex, Stage::Vertex), (of.pixel, Stage::Pixel)];
        programs.into_iter().all(|(hash, stage)| hash.is_none_or(|hash| pack.has(hash, stage)))
    })
}

/// What the names of kept pipelines come from: the programs, and the lists that do not grow while the game runs. (This PC's own is looked at beside
/// the game: [`Programs::keep`](super::programs::Programs::keep).)
fn depends(places: &Places) -> Vec<PathBuf> {
    let own = own_list(places);
    std::iter::once(places.programs.clone()).chain(known(places).into_iter().filter(|list| *list != own)).collect()
}

/// This PC's own list ([`super::met`]).
pub(super) fn own_list(places: &Places) -> PathBuf {
    places.pipelines.join("pc").join(super::met::PIPELINES)
}

fn stands() -> Option<Duration> {
    let seconds = std::env::var("LARP_STARTUP_STALL_S").ok().and_then(|v| v.trim().parse().ok());
    seconds.map_or(Some(STANDS), |s| (s != 0).then_some(Duration::from_secs(s)))
}

/// The log of the process that compiles, beside the game's: `x-prepare.log`.
fn own_log(log: &Path) -> Option<PathBuf> {
    Some(log.with_file_name(format!("{}-prepare.log", log.file_stem()?.to_str()?)))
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
    early_done: u32,
    shown: Far,
}

impl Runs {
    /// With more crashes than this it is the driver or the PC, and not some pipelines.
    const MOST: u32 = 30;
    const IDLE: u32 = 3;

    /// How far all of them are, when this one is so far. `over`: it has ended, and not because somebody wanted that.
    fn far(&mut self, now: Far, over: bool) -> Far {
        let Far { looked, missing, made, work, done, early, early_done, first } = now;
        // (While another one looks for what is missing, it stays as it was.)
        if self.crashes == 0 || missing > 0 || over && looked > 0 {
            self.shown = Far {
                looked,
                missing: self.made + missing,
                made: self.made + made,
                work: self.done + work,
                done: self.done + done,
                early: self.early + early,
                early_done: self.early_done + early_done,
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
        self.early_done += now.early_done.min(now.early);
        self.crashes < Self::MOST && self.idle < Self::IDLE
    }
}

/// Whether a process that ended so crashed: Windows ended it for an error (0xc...). One that was ended from outside, or ended itself, has another code;
/// a console that was closed and a session that ends have these three.
fn crashed(ended: ExitStatus) -> bool {
    const FROM_OUTSIDE: [u32; 3] = [0xc000_013a, 0xc000_0142, 0xc000_026b];
    ended.code().is_some_and(|code| code as u32 >> 30 == 3 && !FROM_OUTSIDE.contains(&(code as u32)))
}

/// A process that compiles, which ends when this one does.
struct Other {
    process: Child,
    _bound: Option<Bound>,
}

impl Other {
    fn start(of: &mut Command) -> Result<Other, String> {
        let process = of.spawn().map_err(|e| format!("another process: {e}"))?;
        // (Without that it still looks by itself whether this one is there: [`ByGame::goes_on`].)
        let bound = Bound::new(&process).inspect_err(|e| tracing::warn!("PC renderer: the process that compiles may outlive this one: {e}")).ok();
        Ok(Other { process, _bound: bound })
    }
}

/// Has another process compile ([`compile_everything`]), and one more when that crashes ([`Runs`]). `look` gets how far it is, again and again, and says
/// whether to go on. Then whether everything is finished that can be, and where Windows keeps its part, even if the player went on early.
/// `relies`: whether Windows' file has what was compiled, and whether that was all of it: only then the driver's own goes.
fn by_another(mut other: Command, look: &mut dyn FnMut(Far) -> bool, relies: &dyn Fn(&Place, bool) -> bool) -> Result<(bool, Option<Place>), String> {
    let sheet = Shared::new()?;
    // SAFETY: a handle of this process that says no more than whether it still runs; one started from here on can have it.
    let own = Owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, true, std::process::id()) }.map_err(|e| format!("a handle of this process: {e}"))?);
    let priority = if super::dlss_inputs::says(FAST) { NORMAL_PRIORITY_CLASS } else { BELOW_NORMAL_PRIORITY_CLASS };
    other.env(SHARED, format!("{},{}", sheet.memory.number(), own.number())).creation_flags(priority.0);
    let mut start = move || Other::start(&mut other);
    let mut other = start()?;
    let ((mut still, mut last), mut stopped, mut runs, mut hung, mut gave_up) = ((Duration::ZERO, Far::default()), None::<Instant>, Runs::default(), false, false);
    // Since when it has nothing left to do but to end, and since when it was ended.
    let (mut through, mut killed) = (None::<Instant>, None::<Instant>);
    let (mut looked, stands) = (Instant::now(), stands());
    // (Nothing: it is still there, and is left to itself.)
    let ended = loop {
        match other.process.try_wait() {
            Ok(None) => {}
            Ok(Some(ended)) if stopped.is_none() && !hung && crashed(ended) && sheet.whole.load(Acquire) == 0 => {
                let far = sheet.far();
                if !runs.again(far, sheet.listed.load(Acquire)) {
                    gave_up = true;
                    tracing::warn!("PC renderer: the process that compiles crashed {} times, now with {ended}; it is not started again", runs.crashes);
                    break Some(ended);
                }
                tracing::warn!("PC renderer: the process that compiles crashed ({ended}) when it had made {} of {}; another one goes on", far.made, far.missing);
                sheet.is(Far::default());
                (still, last, looked) = (Duration::ZERO, Far::default(), Instant::now());
                other = start()?;
            }
            Ok(Some(ended)) => break Some(ended),
            Err(e) => {
                let _ = other.process.kill();
                return Err(format!("the process that compiles: {e}"));
            }
        }
        let far = sheet.far();
        if far != last {
            (still, last) = (Duration::ZERO, far);
        }
        if !look(runs.far(far, false)) && stopped.is_none() {
            sheet.stop.store(1, Release);
            stopped = Some(Instant::now());
        }
        // (One look counts for a second at the most: a PC that slept says nothing of the driver.)
        let now = Instant::now();
        still += (now - std::mem::replace(&mut looked, now)).min(Duration::from_secs(1));
        // (Later on one pipeline alone may take a slow processor longer than that, and there is a window to say so.)
        hung |= far.missing == 0 && still > SILENT;
        if far.missing > 0 && stands.is_some_and(|most| still > most) && stopped.is_none() {
            tracing::warn!("PC renderer: no pipeline was finished for {} s ({} of {}): the game begins without the rest", still.as_secs(), far.made, far.missing);
            sheet.stop.store(1, Release);
            stopped = Some(now);
        }
        if through.is_none() && sheet.whole.load(Acquire) != 0 {
            through = Some(now);
        }
        if hung || [(stopped, PATIENCE), (through, LEAVES)].iter().any(|(since, most)| since.is_some_and(|since| since.elapsed() > *most)) {
            let _ = other.process.kill();
            if killed.get_or_insert(now).elapsed() > LEAVES {
                tracing::warn!(
                    "PC renderer: the process that compiles ({}) does not end, not even by force: it hangs in the driver. The game begins without waiting \
                     for that",
                    other.process.id()
                );
                break None;
            }
        }
        std::thread::sleep(LOOK);
    };
    look(if gave_up { runs.shown } else { runs.far(sheet.far(), stopped.is_none()) });
    let names = sheet.names();
    // Use the same observation for cleanup, the ready marker and the game's cache policy.
    let place = Place::among(&names);
    if driver::should_forget(driver::cache_policy(), place.as_ref().is_some_and(|place| relies(place, sheet.whole.load(Acquire) != 0))) {
        let freed = driver::forget(&names);
        if freed > 0 {
            tracing::info!("PC renderer: {} MiB that the driver had kept of the same are deleted", freed >> 20);
        }
    }
    // (What says that all is there is written behind everything else: however it ended after that, all is there.)
    match (sheet.whole.load(Acquire) != 0, ended) {
        (true, _) => Ok((true, place)),
        (false, _) if stopped.is_some() => Ok((false, place)),
        (false, Some(ended)) if ended.success() => Ok((false, place)),
        (false, Some(ended)) if ended.code() == Some(REFUSES as i32) => {
            Err("the driver refuses every new pipeline for want of memory, and Windows has enough of it: a clean installation of the driver and an empty shader cache have helped".into())
        }
        (false, Some(ended)) => Err(format!("the process that compiles ended with {ended}")),
        (false, None) => Err("the process that compiles hangs in the driver".into()),
    }
}

/// How fast it goes, by the last half minute.
#[derive(Default)]
struct Speed(VecDeque<(Instant, u32)>);

impl Speed {
    /// How long the rest takes; nothing: that is not known yet.
    fn left(&mut self, now: Instant, Far { done, work, .. }: Far) -> Option<Duration> {
        const BACK: Duration = Duration::from_secs(30);
        const FIRST: Duration = Duration::from_secs(5);
        if self.0.back().is_none_or(|(then, _)| now - *then >= Duration::from_secs(1)) {
            self.0.push_back((now, done));
        }
        while self.0.get(1).is_some_and(|(then, _)| now - *then >= BACK) {
            self.0.pop_front();
        }
        let &(then, was) = self.0.front()?;
        let (time, made) = (now - then, done.saturating_sub(was));
        (time >= FIRST && made > 0).then(|| time.mul_f64(f64::from(work.saturating_sub(done)) / f64::from(made)))
    }
}

// ---- The other process -------------------------------------------------------------------------------------------------------------------

/// Whether this process only compiles, and on how many threads.
pub fn only_compiles() -> Option<usize> {
    let threads = std::env::var(COMPILES).ok()?;
    if threads.trim() == "one" {
        return Some(1);
    }
    match threads.trim().parse().ok()? {
        0 => None,
        1 => {
            let processors = std::thread::available_parallelism().map_or(4, |n| n.get());
            super::pipelines::threads_asked(processors).or_else(|| Some(as_many_as(processors, super::limit::ordinary_left())))
        }
        n => Some(n),
    }
}

/// All of the processor's threads but two, as long as there is memory for them: 14 took 3.2 GB of it at the most.
fn as_many_as(processors: usize, left: Option<u64>) -> usize {
    const FOR_OTHERS: u64 = 2 << 30;
    const EACH: u64 = 256 << 20;
    let room = left.map_or(usize::MAX, |left| (left.saturating_sub(FOR_OTHERS) / EACH) as usize);
    processors.saturating_sub(2).min(room.max(4)).max(1)
}

/// The game that started this process.
struct ByGame {
    sheet: Shared,
    process: Owned,
}

impl ByGame {
    /// (Without one somebody started the step by hand.)
    fn handed() -> Option<ByGame> {
        let of = std::env::var(SHARED).ok()?;
        let (sheet, process) = of.split_once(',')?;
        let [sheet, process] = [sheet, process].map(|n| n.parse::<usize>().ok().map(|n| Owned(HANDLE(n as *mut _))));
        Some(ByGame { sheet: Shared::of(sheet?).inspect_err(|why| tracing::warn!(why, "nobody hears how far it is")).ok()?, process: process? })
    }

    /// Tells it how far it is. Whether it wants more. (If it is gone, so is this process.)
    fn goes_on(&self, far: Far) -> bool {
        self.sheet.is(far);
        // SAFETY: a handle that is ours.
        if unsafe { WaitForSingleObject(self.process.0, 0) } != WAIT_TIMEOUT {
            tracing::info!("the game that wanted this is gone");
            gone(0);
        }
        self.sheet.stop.load(Acquire) == 0
    }
}

fn compiler_caches(
    device: &ID3D12Device, graphics: &ID3D12CommandQueue, folder: &Path,
) -> Result<(compiled::Compiled, Option<Finished>, Vec<Wanted>), String> {
    // kept configures cache control before creating the sampler PSO. Only the
    // independent probe may compile before that point, even on rollback.
    let windows_cache = driver::probe_cache(device);
    let (compiled, _, drawn, _) = kept(device, graphics, Some(folder), windows_cache);
    let compiled = compiled.filter(compiled::Compiled::keeps).ok_or("PC renderer: pipelines cannot be kept")?;
    // Track the file actually used by this device, including on older drivers
    // without independent devices and with either explicit cache policy.
    Ok((compiled, finished(device, Some(folder), true), drawn))
}

/// Compiles everything that is missing. This is all such a process does; behind [`super::card`].
pub fn compile_everything(places: &Places, threads: usize) -> Result<(), String> {
    filling::watch(Memory::is_too_much);
    let card::Card { device, graphics, .. } = card::get().ok_or("PC renderer: there is no device")?;
    let folder = folder(places).ok_or("PC renderer: pipelines cannot be kept")?;
    let (compiled, finished, mut drawn) = compiler_caches(device, graphics, &folder)?;
    let pack = Pack::open(&places.programs)?.with_others(std::env::var_os("LARP_PC_RENDER_SWAP").map(Into::into));
    pack.read_ahead();
    let pack = Arc::new(pack);
    let broken = known_broken(device, Some(folder.as_path()));
    let pipelines = Pipelines::with(device, pack.clone(), 0, Some(compiled))?.finishing(finished).without(broken);
    if let Some(over) = trial::asked(&pipelines, &drawn, &known(places), threads) {
        return over;
    }
    // (As if they were drawn with already: the first world the player sees wants them.)
    drawn.extend(named_in(&std::env::var(SECONDS).unwrap_or_default()));
    work(pipelines, &pack, &known(places), drawn, threads, ByGame::handed())
}

/// What Windows has finished of what is kept in `folder`, for this program. `anew`: nothing counts if the game found that Windows lost some of it
/// ([`Mark`]).
fn finished(device: &ID3D12Device, folder: Option<&Path>, anew: bool) -> Option<Finished> {
    let folder = folder?;
    // (It is opened when something is compiled.)
    driver::wake(device).inspect_err(|why| tracing::warn!(why, "PC renderer: the driver's compiler")).ok()?;
    let Some(place) = Place::among(&driver::files()) else {
        tracing::info!("PC renderer: Windows keeps nothing for this driver");
        return None;
    };
    let opened = compiled::card(device).and_then(|head| {
        if anew && repairs() {
            Mark::new(folder, &head, &place).settle();
        }
        std::fs::create_dir_all(folder).and_then(|()| Finished::open(folder, &head, &place)).map_err(|e| e.to_string())
    });
    opened.inspect_err(|why| tracing::warn!(why, "PC renderer: what is finished cannot be written down")).ok()
}

fn work(mut pipelines: Pipelines, pack: &Pack, lists: &[PathBuf], drawn: Vec<Wanted>, threads: usize, game: Option<ByGame>) -> Result<(), String> {
    let guarded = guard_enabled(std::env::var("LARP_PC_PREPARE_MEM_GUARD").ok().as_deref());
    tracing::info!("preparation: {threads} workers requested, LARP_PC_PREPARE_MEM_GUARD={guarded}, {FAST}={}", fast());
    let hand = game.as_ref().map(|g| &g.sheet.hand);
    let suspects = game.as_ref().map_or_else(HashMap::new, |g| after_a_crash(&pipelines, &g.sheet));
    let look = |far| game.as_ref().is_none_or(|g| g.goes_on(far));
    let result = all(&pipelines, pack, lists, drawn, threads, When::Before, hand, &suspects, &look);
    report_peak();
    let (said, whole) = result?;
    // (While they are open.)
    let files = driver::files();
    // Do not let a late write failure leave a ready marker that would
    // suppress the next scan. Keep driver::quiet and the device lifetime intact.
    let whole = if fast() && !pipelines.finish_writes() {
        tracing::warn!("PC renderer: incomplete pipeline writes, the next start will check again");
        false
    } else {
        whole
    };
    drop(pipelines);
    if let Some(game) = &game {
        game.sheet.write(&files);
        game.sheet.whole.store(whole.into(), Release);
    }
    tracing::info!("PC renderer: the driver and Windows have something of it in: {}", files.join("; "));
    let end = if whole { "every pipeline is compiled and there is nothing else to do" } else { "not every pipeline is compiled" };
    tracing::info!("PC renderer: {end}: {said}");
    Ok(())
}

/// How long no pipeline was finished.
struct Still {
    made: usize,
    looked: Instant,
    time: Duration,
}

impl Still {
    fn new(now: Instant) -> Still {
        Still { made: 0, looked: now, time: Duration::ZERO }
    }

    /// (One look counts for a second at the most, as in [`by_another`].)
    fn look(&mut self, made: usize, now: Instant) -> Duration {
        let passed = now.saturating_duration_since(std::mem::replace(&mut self.looked, now)).min(Duration::from_secs(1));
        self.time = if std::mem::replace(&mut self.made, made) == made { self.time + passed } else { Duration::ZERO };
        self.time
    }
}

/// When the process that compiles ends itself because the driver does not come back. (The game that started it gives up before that and begins; Prepare
/// Shaders in the launcher would wait for ever.)
fn gives_up() -> Option<Duration> {
    stands().map(|most| most + 2 * PATIENCE)
}

/// Whether the driver found no memory for this one.
fn for_memory(why: &str) -> bool {
    why.contains("(0x8007000E)")
}

/// Whether the driver refuses whatever it is given: `refused` for want of memory, not one made anew (`new`), and `there` is memory. Seen with NVIDIA's
/// 621.47 on two PCs; on one a clean installation of the driver and an empty shader cache ended it. Each that is refused leaves some 10 MiB behind for
/// good, so the process would fill the PC and end for that ([`filling`]), and one more after it, thirty times.
fn refuses(refused: u32, new: bool, there: impl FnOnce() -> bool) -> bool {
    refused >= REFUSED && !new && there()
}

/// Windows accounts driver allocations to the process. Shared driver workers
/// make a per-thread peak unreliable, so log the process high-water marks.
fn report_peak() {
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut counters = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    // SAFETY: the current process, writable counters of the stated size.
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, counters.cb) }.as_bool() {
        tracing::info!("preparation: peak process commit {} MiB, peak working set {} MiB", counters.PeakPagefileUsage >> 20, counters.PeakWorkingSetSize >> 20);
    } else {
        tracing::warn!("preparation: could not query process memory: {}", std::io::Error::last_os_error());
    }
}

/// What the process before this one left when it crashed: the pipeline it crashed on alone goes on the list, those it had in hand are to be made alone.
fn after_a_crash(pipelines: &Pipelines, sheet: &Sheet) -> HashMap<Name, usize> {
    let suspects = sheet.hand.left(&mut |name, of| {
        tracing::warn!("PC renderer: the driver's compiler crashed on this pipeline again, or took too much memory, when it was made alone, so it is left out from now on: {name:032x} {of}");
        if let Some(broken) = pipelines.broken() {
            broken.add(name, of);
            // (Before anything is looked at: what stands in for it is compiled in this same run.)
            theirs::crashed_on(broken);
        }
        sheet.listed.fetch_add(1, Release);
    });
    if !suspects.is_empty() {
        tracing::warn!("PC renderer: the process that compiled before crashed; {} pipelines that were in hand then are made first, one at a time:", suspects.len());
        suspects.iter().for_each(|(name, &at)| tracing::warn!("PC renderer: was in hand: {name:032x} {}", sheet.hand.called(at)));
    }
    suspects
}

/// Compiles every pipeline the engine is known to create (`lists`: [`created`]; one that is not there is passed over) that is not kept on disk yet.
/// It can be broken off at any time: what is written stays. `look` gets how far it is, again and again, and says whether to go on. What came of it, in
/// words, and whether nothing is missing now. (Without a list nobody knows that: [`alone`].) `hand`: where it says what each thread compiles; `suspects`: what
/// goes first, one at a time, with its places there ([`after_a_crash`]).
#[allow(clippy::too_many_arguments)]
fn all(
    pipelines: &Pipelines,
    pack: &Pack,
    lists: &[PathBuf],
    drawn: Vec<Wanted>,
    threads: usize,
    when: When,
    hand: Option<&InHand>,
    suspects: &HashMap<Name, usize>,
    look: &dyn Fn(Far) -> bool,
) -> Result<(String, bool), String> {
    let mut listed = Vec::new();
    for list in lists.iter().filter(|l| l.exists()) {
        match created::pipelines(list) {
            Ok(some) => listed.extend(some),
            Err(why) => tracing::warn!(why, "PC renderer: a list of pipelines is passed over"),
        }
    }
    // (A first start with nobody's list: the engine shows them while it runs, and [`super::met`] writes them down.)
    let has_list = !listed.is_empty();
    if !has_list {
        listed = alone(pack);
        tracing::info!("PC renderer: no list of the engine's pipelines is there yet: the {} of compute programs are compiled, which need none", listed.len());
    } else {
        // (In the lists of some PCs they are, too: each is compiled once.)
        listed.extend(met(pack).cloned());
    }
    // (Behind this PC's own. What fades elsewhere has its form for that compiled here, too.)
    let others = often(OFTEN, &listed, &drawn);
    let fast = when == When::Before && fast();
    let scan = super::ahead::StateScan::for_device(pipelines);
    let wanted = if fast {
        let mut drawn = drawn;
        drawn.extend(others);
        super::ahead::in_order_fast(listed, drawn, scan)
    } else {
        super::ahead::in_order_for(listed, [drawn, others].concat(), scan)
    };
    let many = wanted.len();
    let failed = Mutex::new(Vec::<String>::new());
    let (suspected, never) = (Mutex::new(HashMap::<usize, usize>::new()), AtomicUsize::new(0));
    let mut looks = |n: usize| look(Far { looked: n as u32, ..Far::default() });
    let mut checked = Vec::new();
    let alike = AtomicUsize::new(0);
    let (looked, missing) = if fast && pack.stable() {
        // One slot per description. No global push lock or sort, and no second
        // lookup of the name, driver cache, bindings or selected shader pair.
        let scan = Scan::default();
        let slots: Vec<_> = (0..many).map(|_| OnceLock::new()).collect();
        let looked = batch(many, threads, when, None, &mut looks, &|i| {
            let (of, quad) = &wanted[i].1;
            let _ = slots[i].get_or_init(|| scan.check(pipelines, of, *quad));
        })?;
        drop(scan);
        let mut missing = Vec::new();
        let (mut drawn_names, mut listed_names) = (HashSet::new(), HashSet::new());
        for (i, slot) in slots.into_iter().enumerate() {
            match slot.into_inner() {
                Some(Ok(Some(job))) if job.missing == Missing::Never => {
                    never.fetch_add(1, Relaxed);
                }
                // (Of those that differ in their depth bias alone one is enough.)
                Some(Ok(Some(job))) if pipelines.listed(&wanted[i].1.0) && !listed_names.insert(job.name) => drop(alike.fetch_add(1, Relaxed)),
                Some(Ok(Some(job))) => {
                    missing.push((i, job.missing));
                    if let Some(&at) = suspects.get(&job.name) {
                        lock(&suspected).insert(i, at);
                    }
                    // The description scan keeps duplicates in the explicit drawn list.
                    // If an extra compute form was already drawn, retain the
                    // ordinary late check for that second request only.
                    let unique = wanted[i].0 != 0 || drawn_names.insert(job.name);
                    // Each slot has one consumer. Retire its ticket promptly so the
                    // last sibling releases the tuple's reference to rewritten DXIL.
                    checked.push(Mutex::new(unique.then_some(job)));
                }
                Some(Err(why)) => lock(&failed).push(why),
                _ => {}
            }
        }
        (looked, missing)
    } else {
        let missing = Mutex::new(Vec::<(usize, Missing)>::new());
        let listed = Mutex::new(HashSet::<Name>::new());
        let looked = batch(many, threads, when, None, &mut looks, &|i| {
            when.begins(pipelines);
            match pipelines.missing(&wanted[i].1.0, wanted[i].1.1) {
                Ok((Missing::Nothing, _)) => {}
                Ok((Missing::Never, _)) => drop(never.fetch_add(1, Relaxed)),
                Ok((_, name)) if pipelines.listed(&wanted[i].1.0) && !lock(&listed).insert(name) => drop(alike.fetch_add(1, Relaxed)),
                Ok((what, name)) => {
                    lock(&missing).push((i, what));
                    if let Some(&at) = suspects.get(&name) {
                        lock(&suspected).insert(i, at);
                    }
                }
                Err(why) => lock(&failed).push(why),
            }
        })?;
        let mut missing = missing.into_inner().unwrap_or_else(PoisonError::into_inner);
        missing.sort_unstable_by_key(|(i, _)| *i);
        (looked, missing)
    };
    let (never, many) = (never.into_inner(), many - alike.into_inner());
    let there = many - missing.len() - lock(&failed).len() - never;
    let suspected = suspected.into_inner().unwrap_or_else(PoisonError::into_inner);
    if let Some(hand) = hand.filter(|_| looked) {
        // (Made after all, before the crash, or not wanted any more.)
        suspects.values().filter(|at| !suspected.values().any(|a| a == *at)).for_each(|&at| hand.ends(at));
    }
    // Only the missing states survive the scan. Move suspects first so they run alone before parallel compilation.
    let (turn, pairs): (Vec<(Wanted, u32, Option<usize>, Option<usize>)>, _) = if fast {
        let bytes = |k: usize| {
            if let Some(ticket) = checked.get(k) && let Some(job) = lock(ticket).as_ref() {
                return job.shader_bytes();
            }
            // Swap folders and duplicate drawn requests use the ordinary lookup.
            let (of, quad) = &wanted[missing[k].0].1;
            super::pipelines::shader_bytes(pack, of, *quad)
        };
        let lpt = lpt().then_some(&bytes as &dyn Fn(usize) -> usize);
        let families = prepare_dedup::families(pack, &wanted, &missing);
        let (costs, gate) = PairGate::of(&wanted, &missing, &families, threads, &|of| pipelines.work(of), lpt);
        let mut jobs = missing.into_iter().zip(costs).enumerate().peekable();
        let mut turn: Vec<(Wanted, u32, Option<usize>, Option<usize>)> = wanted.into_iter().enumerate().filter_map(|(i, (_, of))| {
            jobs.next_if(|(_, ((index, _), _))| *index == i).map(|(k, (_, work))| (of, work, suspected.get(&i).copied(), Some(k)))
        }).collect();
        debug_assert!(jobs.next().is_none());
        if !suspected.is_empty() {
            turn.sort_by_key(|(.., suspect, _)| suspect.is_none());
        }
        (turn, Some(gate))
    } else {
        let mut turn = in_turn(&wanted, &missing, &|of| pipelines.work(of));
        turn.sort_by_key(|(i, _)| !suspected.contains_key(i));
        let mut wanted: Vec<_> = wanted.into_iter().map(|(_, of)| Some(of)).collect();
        let jobs = turn.into_iter().map(|(i, work)| {
            let of = wanted.get_mut(i).and_then(Option::take).ok_or_else(|| format!("invalid or repeated pipeline index {i}"))?;
            Ok((of, work, suspected.get(&i).copied(), None))
        }).collect::<Result<_, String>>()?;
        (jobs, None)
    };
    let work: u32 = turn.iter().map(|(_, work, ..)| work).sum();
    let leads = || turn.iter().filter(|(of, ..)| first(&of.0));
    let (early, first_left) = (leads().map(|(_, work, ..)| work).sum(), AtomicU32::new(leads().count() as u32));
    let early_done = AtomicU32::new(0);
    let (done, took, began) = (AtomicU32::new(0), AtomicU32::new(0), Instant::now());
    let said = |made: usize| {
        let (done, took, minutes, failed) = (done.load(Relaxed), took.load(Relaxed), began.elapsed().as_secs_f64() / 60.0, lock(&failed));
        format!(
            "{made} of {} compiled in {minutes:.1} minutes, {:.0} % of the work ({done} ms expected, {took} on {threads} threads), {there} of {} were \
             there, {} cannot be{}; {}{}",
            turn.len(),
            f64::from(done) / f64::from(work.max(1)) * 100.0,
            many,
            failed.len(),
            if never > 0 { format!(", {never} the driver's compiler crashes on") } else { String::new() },
            pipelines.kept(),
            failed.first().map_or(String::new(), |f| format!("; the first that cannot be: {f}"))
        )
    };
    let (called, often_said) = when.says();
    if when == When::Beside && !turn.is_empty() {
        tracing::info!("PC renderer: {} pipelines are left, {:.0} s of a thread: they are compiled beside the game on {threads} threads, behind all else", turn.len(), f64::from(work) / 1000.0);
    }
    let (mut last, mut at) = (Instant::now(), 0);
    let own = when == When::Before && only_compiles().is_some();
    let (mut still, gives_up) = (Still::new(last), gives_up().filter(|_| own));
    let refused = AtomicU32::new(0);
    let mut looks = |made: usize| {
        at = made;
        if own && refuses(refused.load(Relaxed), pipelines.has_new(), || Memory::now().is_some_and(|now| now.is_there())) {
            tracing::warn!(
                "PC renderer: {called}: the driver has refused {} pipelines for want of memory and made none, and Windows has enough of it: this process ends. \
                 A clean installation of the driver and an empty shader cache have helped: {}",
                refused.load(Relaxed),
                said(made)
            );
            gone(REFUSES);
        }
        let stood = still.look(made, Instant::now());
        if made < turn.len() && gives_up.is_some_and(|most| stood > most) {
            tracing::warn!("PC renderer: {called}: the driver has not finished a pipeline for {} s, and this process ends: {}", stood.as_secs(), said(made));
            gone(STOOD_STILL);
        }
        if last.elapsed() >= often_said {
            last = Instant::now();
            tracing::info!("PC renderer: {called}: {}", said(made));
        }
        let first = first_left.load(Acquire);
        let done = done.load(Relaxed);
        let early_done = if fast { early_done.load(Relaxed) } else { done.min(early) };
        let far = Far { looked: many as u32, missing: turn.len() as u32, made: made as u32, work, done, early, early_done, first };
        look(far) && pipelines.not_kept() < LOST
    };
    let make = |k: usize| {
        when.begins(pipelines);
        let ((of, quad), work, suspect, ticket_idx) = &turn[k];
        let began = Instant::now();
        let mut place = *suspect;
        let mut begins = |name, of: &dyn std::fmt::Display| {
            if let Some(hand) = hand {
                match *suspect {
                    Some(at) => hand.alone(at),
                    // (The alternate of one that was refused takes its place.)
                    None => {
                        if let Some(before) = place.take() {
                            hand.ends(before);
                        }
                        place = hand.begins(name, of);
                    }
                }
            }
        };
        let result = match ticket_idx.and_then(|idx| checked.get(idx)).and_then(|slot| lock(slot).take()) {
            Some(job) => job.keep_told(pipelines, of, *quad, &mut begins),
            None => pipelines.keep_told(of, *quad, &mut begins),
        };
        if let Err(why) = result {
            refused.fetch_add(for_memory(&why).into(), Relaxed);
            lock(&failed).push(why);
        }
        took.fetch_add(began.elapsed().as_millis() as u32, Relaxed);
        if suspect.is_some() {
            // (The driver's own threads may be the ones that crash on it.)
            let since = Instant::now();
            driver::quiet(&mut |_| since.elapsed() < CALM);
        }
        if let Some((hand, at)) = hand.zip(place) {
            hand.ends(at);
        }
        done.fetch_add(*work, Relaxed);
        if first(of) {
            if fast {
                early_done.fetch_add(*work, Relaxed);
            }
            first_left.fetch_sub(1, Release);
        }
    };
    let alone = turn.iter().filter(|(.., suspect, _)| suspect.is_some()).count();
    let pairs_rest = if alone == 0 { pairs.as_ref() } else { None };
    let whole = looked
        && (alone == 0 || batch(alone, 1, when, None, &mut looks, &make)?)
        && batch(turn.len() - alone, threads, when, pairs_rest, &mut |made| looks(alone + made), &|k| make(alone + k))?;
    if whole && !turn.is_empty() && when == When::Before {
        // (What it gives Windows it betters behind everybody's back.)
        let since = Instant::now();
        driver::quiet(&mut |_| since.elapsed() < BETTERED && looks(turn.len()));
    }
    if pipelines.not_kept() >= LOST {
        tracing::warn!("PC renderer: what is compiled cannot be written: is the disk full?");
    }
    Ok((said(at), whole && has_list))
}

/// The pipelines that are a program of the pack and nothing else: those of compute. (What draws has a state besides, which only the engine says.) The
/// engine creates one of each, and of what a first session has compiled they are most of the work (`docs/PC_RENDER.md`).
pub(super) fn alone(pack: &Pack) -> Vec<Pipeline> {
    pack.programs().filter(|(_, stage)| *stage == Stage::Compute).map(|(hash, _)| Pipeline::compute(hash, 0)).collect()
}

/// The order to compile `missing` in (places in `wanted`: [`super::ahead::in_order`]), each with what it costs.
///
/// When the driver has just had the programs of a pipeline it is through with it in no time; but two threads with the same programs at the same time do
/// all of it twice. So of what is wanted alike, one with each pair of programs goes first, and of these the largest: the game would stand still for
/// longest because of them, and at the end the last of them would keep everybody waiting for one thread. The compute programs go before all others
/// ([`first`]).
fn in_turn(wanted: &[(u8, Wanted)], missing: &[(usize, Missing)], work: &dyn Fn(&Pipeline) -> u32) -> Vec<(usize, u32)> {
    let mut known = HashSet::new();
    let costs = |&(i, what): &(usize, Missing)| {
        let (of, quad) = &wanted[i].1;
        let new = known.insert(pair_key(of, *quad));
        let whole = if new { work(of).max(AGAIN) } else { AGAIN };
        (i, if what == Missing::Rest { whole.div_ceil(REST) } else { whole })
    };
    let mut turn: Vec<_> = missing.iter().map(costs).collect();
    turn.sort_by_key(|&(i, work)| (!first(&wanted[i].1.0), wanted[i].0, Reverse(work)));
    turn
}

/// All indices are in exactly one seed queue or one seed's private list.
/// Only the worker that popped a seed can publish its list, and only after
/// does(seed) returns. Thus each index can be popped once, and an empty
/// queue with jobs left always has an in-flight producer (no dependency cycle).
struct PairGate(Mutex<PairQueues>);

#[derive(Default)]
struct PairQueues {
    compute_seeds: VecDeque<usize>,
    compute_ready: VecDeque<usize>,
    seeds: VecDeque<usize>,
    ready: VecDeque<usize>,
    /// The seed's kind determines where to publish its siblings, even if both kinds finish together.
    siblings: HashMap<usize, (bool, Vec<usize>)>,
}

impl PairGate {
    /// With families by the hashes of the programs.
    #[cfg(test)]
    fn new(
        wanted: &[(u8, Wanted)], missing: &[(usize, Missing)], threads: usize, work: &dyn Fn(&Pipeline) -> u32,
        shader_bytes: Option<&dyn Fn(usize) -> usize>,
    ) -> (Vec<u32>, Self) {
        let families: Vec<_> = missing.iter().map(|&(i, _)| pair_key(&wanted[i].1.0, wanted[i].1.1)).collect();
        Self::of(wanted, missing, &families, threads, work, shader_bytes)
    }

    /// `families`: for each of `missing`, which programs it has ([`prepare_dedup::families`]).
    fn of(
        wanted: &[(u8, Wanted)], missing: &[(usize, Missing)], families: &[PairKey], threads: usize, work: &dyn Fn(&Pipeline) -> u32,
        shader_bytes: Option<&dyn Fn(usize) -> usize>,
    ) -> (Vec<u32>, Self) {
        let mut groups = HashMap::new();
        let mut costs = vec![AGAIN; missing.len()];
        let mut queues = PairQueues::default();
        let mut seeds = Vec::new();
        for (k, (&(_, what), family)) in missing.iter().zip(families).enumerate() {
            let (seed, others) = groups.entry(*family).or_insert_with(|| (k, Vec::new()));
            if k != *seed {
                // A whole compile warms the shaders even when the first
                // description encountered only needs its driver half restored.
                if what == Missing::Whole && missing[*seed].1 == Missing::Rest {
                    others.push(std::mem::replace(seed, k));
                } else {
                    others.push(k);
                }
            }
        }
        let of = |k: usize| &wanted[missing[k].0];
        for (seed, others) in groups.into_values() {
            seeds.push(seed);
            costs[seed] = work(&of(seed).1.0).max(AGAIN);
            if !others.is_empty() {
                queues.siblings.insert(seed, (first(&of(seed).1.0), others));
            }
        }
        for (cost, &(_, what)) in costs.iter_mut().zip(missing) {
            if what == Missing::Rest {
                *cost = cost.div_ceil(REST);
            }
        }
        if let Some(bytes) = shader_bytes {
            // Sort once per family, independently of progress estimates and
            // cache hits. The compact index breaks ties across randomized maps.
            seeds.sort_by_cached_key(|&k| {
                let siblings = queues.siblings.get(&k).map_or(0, |(_, others)| others.len());
                (Reverse(bytes(k)), Reverse(siblings), k)
            });
            (queues.compute_seeds, queues.seeds) = seeds.into_iter().partition(|&k| first(&of(k).1.0));
            return (costs, Self(Mutex::new(queues)));
        }
        seeds.sort_unstable_by_key(|&k| (Reverse(costs[k]), of(k).0, k));

        // Give the heaviest available seed the earliest free position. Reserve
        // a worker-width gap before reusing either shader. Empty positions
        // disappear when there are no independent seeds to fill them.
        let width = threads.clamp(1, 64);
        let (mut mesh, mut pixel, mut occupied) = (HashMap::new(), HashMap::new(), HashSet::new());
        let (mut next, mut spread) = (0, Vec::new());
        for seed in seeds {
            let ([_, mesh_of, _, pixel_of], ..) = families[seed];
            if first(&of(seed).1.0) {
                queues.compute_seeds.push_back(seed);
                continue;
            }
            let mut slot = next;
            if let Some(until) = mesh_of.and_then(|h| mesh.get(&h)) {
                slot = slot.max(*until);
            }
            if let Some(until) = pixel_of.and_then(|h| pixel.get(&h)) {
                slot = slot.max(*until);
            }
            while !occupied.insert(slot) {
                slot += 1;
            }
            while occupied.contains(&next) {
                next += 1;
            }
            if let Some(h) = mesh_of {
                mesh.insert(h, slot + width);
            }
            if let Some(h) = pixel_of {
                pixel.insert(h, slot + width);
            }
            spread.push((slot, seed));
        }
        spread.sort_unstable();
        queues.seeds.extend(spread.into_iter().map(|(_, seed)| seed));
        (costs, Self(Mutex::new(queues)))
    }

    /// Prefer runnable compute jobs, then graphics. Within each kind, reuse the
    /// most recently warmed shaders before starting another seed. Only seeds publish.
    fn take(&self) -> Option<(usize, bool)> {
        let mut q = lock(&self.0);
        q.compute_ready.pop_back().map(|k| (k, false))
            .or_else(|| q.compute_seeds.pop_front().map(|k| (k, true)))
            .or_else(|| q.ready.pop_back().map(|k| (k, false)))
            .or_else(|| q.seeds.pop_front().map(|k| (k, true)))
    }

    fn finished(&self, k: usize) {
        let mut q = lock(&self.0);
        if let Some((compute, siblings)) = q.siblings.remove(&k) {
            let ready = if compute { &mut q.compute_ready } else { &mut q.ready };
            ready.extend(siblings);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The old 256 MiB/thread estimate came from one 3.2 GB, 14-thread run. It
/// doesn't bound a driver's peak. Keep room for a second such burst per worker
/// and sample again throughout both the cache scan and the actual compiles.
const PER_WORKER: u64 = 512 << 20;
const COMMIT_RESERVE: u64 = 3 << 30;
const RAM_RESERVE: u64 = 2 << 30;
const CRITICAL_TIMEOUT: Duration = Duration::from_secs(30);
const RECOVERY: Duration = Duration::from_millis(500);

fn guard_enabled(value: Option<&str>) -> bool {
    !value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

#[derive(Clone, Copy)]
pub(super) struct Headroom {
    pub(super) commit: u64,
    pub(super) ram: u64,
}

impl Headroom {
    pub(super) fn now() -> Option<Self> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        // SAFETY: writable MEMORYSTATUSEX with the required length.
        (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some(Self { commit: m.ullAvailPageFile, ram: m.ullAvailPhys })
    }

    fn slots(self, max: usize) -> usize {
        // A single worker can still make progress under moderate pressure.
        // Below this floor even a single driver call risks exhausting commit.
        if self.commit < 1 << 30 || self.ram < PER_WORKER {
            return 0;
        }
        let room = self.commit.saturating_sub(COMMIT_RESERVE).min(self.ram.saturating_sub(RAM_RESERVE));
        ((room / PER_WORKER) as usize).clamp(1, max)
    }
}

struct Gate {
    max: usize,
    active: usize,
    recovering: Option<Instant>,
    paused: Option<Instant>,
    unknown: bool,
}

impl Gate {
    fn new(max: usize) -> Self {
        Self { max, active: max, recovering: None, paused: None, unknown: false }
    }

    fn sample(&mut self, now: Instant, free: Option<Headroom>) -> Result<usize, String> {
        let target = match free {
            Some(free) => free.slots(self.max),
            None => {
                if !self.unknown {
                    tracing::warn!("preparation: GlobalMemoryStatusEx failed, limiting compilation to one worker");
                    self.unknown = true;
                }
                // A failed query must not release a pause under critical pressure.
                self.active.min(1)
            }
        };
        let old = self.active;
        if target <= old {
            self.active = target;
            self.recovering = None;
        } else if now.duration_since(*self.recovering.get_or_insert(now)) >= RECOVERY {
            self.active += 1;
            self.recovering = None;
        }
        if old != self.active && let Some(free) = free {
            let (commit, ram) = (free.commit >> 20, free.ram >> 20);
            if self.active < old {
                tracing::warn!("preparation: {} of {} workers allowed, {commit} MiB free commit, {ram} MiB free RAM", self.active, self.max);
            } else {
                tracing::info!("preparation: resumed {} of {} workers, {commit} MiB free commit, {ram} MiB free RAM", self.active, self.max);
            }
        }
        if self.active != 0 {
            self.paused = None;
        } else if now.duration_since(*self.paused.get_or_insert(now)) >= CRITICAL_TIMEOUT {
            return Err("preparation paused for 30 s without enough free system commit or RAM. Close other applications or check the Windows page file. Completed pipelines are kept for the next start".into());
        }
        Ok(self.active)
    }
}

fn batch(n: usize, threads: usize, when: When, pairs: Option<&PairGate>, look: &mut dyn FnMut(usize) -> bool, does: &(dyn Fn(usize) + Sync)) -> Result<bool, String> {
    if when == When::Beside || !guard_enabled(std::env::var("LARP_PC_PREPARE_MEM_GUARD").ok().as_deref()) {
        return dispatch(n, threads.max(1), pairs, look, does, || Ok(threads.max(1)));
    }
    // Bound even an explicit LARP_PC_RENDER_COMPILE count before spawning.
    let mut gate = Gate::new(threads.clamp(1, 64).min(n.max(1)));
    let max = gate.max;
    dispatch(n, max, pairs, look, does, || gate.sample(Instant::now(), Headroom::now()))
}

/// Fixed budget used by the scheduling tests and measurements.
#[cfg(test)]
fn each(n: usize, threads: usize, look: &mut dyn FnMut(usize) -> bool, does: &(dyn Fn(usize) + Sync)) -> bool {
    dispatch(n, threads.max(1), None, look, does, || Ok(threads.max(1))).unwrap_or_else(|why| {
        tracing::warn!(why, "preparation: fixed worker batch failed");
        false
    })
}

/// Run every index once. On cancellation, finish only jobs already in flight.
fn dispatch(
    n: usize,
    threads: usize,
    pairs: Option<&PairGate>,
    look: &mut dyn FnMut(usize) -> bool,
    does: &(dyn Fn(usize) + Sync),
    mut budget: impl FnMut() -> Result<usize, String>,
) -> Result<bool, String> {
    if n == 0 {
        look(0);
        return Ok(true);
    }
    let (next, done, allowed) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|s| {
        // Wake parked workers on every exit, including a thread creation failure
        // or unwinding in the progress callback. The scope joins them afterwards.
        struct Stop<'a>(&'a AtomicUsize);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(usize::MAX, Relaxed);
            }
        }
        let _stop = Stop(&allowed);
        let work = |worker| {
            while next.load(Relaxed) < n {
                let slots = allowed.load(Relaxed);
                if slots == usize::MAX {
                    break;
                }
                // Park before claiming an index. A smaller budget cannot lose work.
                if worker >= slots {
                    std::thread::sleep(LOOK);
                    continue;
                }
                let (i, seed) = if let Some(pairs) = pairs {
                    let Some(job) = pairs.take() else {
                        // Only in-flight seeds can unblock more work. Never hold
                        // a job or a lock while waiting for them or for memory.
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    };
                    next.fetch_add(1, Relaxed);
                    job
                } else {
                    let i = next.fetch_add(1, Relaxed);
                    if i >= n {
                        break;
                    }
                    (i, false)
                };
                does(i);
                if seed && let Some(pairs) = pairs {
                    pairs.finished(i);
                }
                done.fetch_add(1, Relaxed);
            }
        };
        let mut all = Vec::<std::thread::ScopedJoinHandle<'_, ()>>::new();
        loop {
            if !look(done.load(Relaxed)) {
                break;
            }
            if next.load(Relaxed) < n {
                // A worker can only exit early by unwinding. Let scope propagate
                // the panic even if the only other workers are parked.
                if all.iter().any(|t| t.is_finished()) {
                    break;
                }
                let slots = budget()?.min(threads).min(n);
                allowed.store(slots, Relaxed);
                // Don't even allocate a thread's stack until there's room for it.
                for worker in all.len()..slots {
                    let thread = std::thread::Builder::new().name(format!("prepare {worker}")).spawn_scoped(s, move || work(worker))
                        .map_err(|e| format!("starting preparation worker {worker}: {e}"))?;
                    all.push(thread);
                }
            } else if all.iter().all(|t| t.is_finished()) {
                break;
            }
            std::thread::sleep(LOOK);
        }
        Ok::<_, String>(())
    })?;
    look(done.load(Relaxed));
    Ok(done.load(Relaxed) == n)
}

#[cfg(test)]
mod memory_tests {
    use super::*;

    const HEALTHY: Headroom = Headroom { commit: 20 << 30, ram: 12 << 30 };
    const LOW: Headroom = Headroom { commit: COMMIT_RESERVE - 1, ..HEALTHY };
    const CRITICAL: Headroom = Headroom { ram: PER_WORKER - 1, ..HEALTHY };

    #[test]
    fn memory_guard_defaults_on_and_either_limit_can_throttle() {
        assert!(guard_enabled(None));
        for value in ["", "1", "on", "unknown"] {
            assert!(guard_enabled(Some(value)));
        }
        for value in ["0", " Off ", "FALSE", "no"] {
            assert!(!guard_enabled(Some(value)));
        }
        assert_eq!(HEALTHY.slots(8), 8);
        assert_eq!(HEALTHY.slots(1), 1);
        assert_eq!(LOW.slots(32), 1);
        assert_eq!(Headroom { ram: RAM_RESERVE - 1, ..HEALTHY }.slots(32), 1);
        assert_eq!(Headroom { commit: COMMIT_RESERVE + 2 * PER_WORKER, ..HEALTHY }.slots(32), 2);
        assert_eq!(Headroom { ram: RAM_RESERVE + 3 * PER_WORKER, ..HEALTHY }.slots(32), 3);
        assert_eq!(CRITICAL.slots(32), 0);
        assert_eq!(Headroom { commit: (1 << 30) - 1, ..HEALTHY }.slots(32), 0);
        assert_eq!(Headroom { commit: 1 << 30, ram: PER_WORKER }.slots(32), 1);
    }

    #[test]
    fn a_short_recovery_does_not_release_the_whole_pool() {
        let mut gate = Gate::new(16);
        let start = Instant::now();
        let mut tick = |n, free| gate.sample(start + RECOVERY * n, free).unwrap();
        assert_eq!(tick(0, Some(HEALTHY)), 16);
        assert_eq!(tick(1, Some(LOW)), 1);
        assert_eq!(tick(2, Some(HEALTHY)), 1);
        assert_eq!(tick(3, Some(LOW)), 1);
        assert_eq!(tick(4, Some(HEALTHY)), 1);
        assert_eq!(tick(5, Some(HEALTHY)), 2);
        assert_eq!(tick(6, None), 1);
        assert_eq!(tick(7, Some(CRITICAL)), 0);
        assert_eq!(tick(8, None), 0);
        assert_eq!(tick(9, Some(HEALTHY)), 0);
        assert_eq!(tick(10, Some(HEALTHY)), 1);
    }

    #[test]
    fn persistent_pressure_is_a_recoverable_error_not_false_completion() {
        let mut gate = Gate::new(4);
        let start = Instant::now();
        assert_eq!(gate.sample(start, Some(CRITICAL)), Ok(0));
        let why = gate.sample(start + CRITICAL_TIMEOUT, Some(CRITICAL)).unwrap_err();
        assert!(why.contains("commit") && why.contains("next start"));
        let mut first = true;
        let result = dispatch(5, 4, None, &mut |_| true, &|_| panic!("no memory"), || {
            if std::mem::take(&mut first) { Ok(0) } else { Err(why.clone()) }
        });
        assert_eq!(result, Err(why));
    }

    #[test]
    fn a_pause_finishes_in_flight_jobs_and_can_still_be_cancelled() {
        let began = Instant::now();
        let started = AtomicUsize::new(0);
        let release = AtomicBool::new(false);
        let run = |_| {
            started.fetch_add(1, Relaxed);
            while !release.load(Acquire) {
                assert!(began.elapsed() < Duration::from_secs(5));
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let mut paused = false;
        let budget = || {
            if paused {
                release.store(true, Release);
            }
            paused |= started.load(Relaxed) == 2;
            Ok(if paused { 0 } else { 2 })
        };
        let mut progress = 0;
        let mut look = |done| {
            progress = done;
            done < 2 && began.elapsed() < Duration::from_secs(5)
        };
        assert_eq!(dispatch(100, 4, None, &mut look, &run, budget), Ok(false));
        assert_eq!((started.load(Relaxed), progress), (2, 2));
    }

    #[test]
    fn parked_workers_can_cancel_or_resume_without_losing_indices() {
        let calls = AtomicUsize::new(0);
        let mut progress = 99;
        assert!(!dispatch(20, 3, None, &mut |n| { progress = n; false }, &|_| { calls.fetch_add(1, Relaxed); }, || Ok(0)).unwrap());
        assert_eq!((progress, calls.load(Relaxed)), (0, 0));
        let completed = Mutex::new(Vec::new());
        let mut samples = 0;
        let mut limit = || {
            samples += 1;
            Ok(if samples <= 2 { 0 } else { 1 })
        };
        let run = |index| lock(&completed).push(index);
        assert!(dispatch(1000, 4, None, &mut |n| { progress = n; true }, &run, &mut limit).unwrap());
        assert_eq!(progress, 1000);
        assert_eq!(*lock(&completed), (0..1000).collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod family_tests {
    use super::*;

    /// Twins under other hashes wait for the first of them, and nothing is made in the place of another: every pipeline has its own turn.
    #[test]
    fn twins_go_behind_the_first_of_their_family() {
        let draw = |mesh, pixel| (0, (Pipeline { mesh: Some(mesh), pixel: Some(pixel), compute: None, vertex: None, graphics: None, form: 0 }, false));
        let wanted = [draw(1, 11), draw(2, 12), draw(3, 13), draw(2, 12)];
        let missing: Vec<_> = (0..wanted.len()).map(|i| (i, Missing::Whole)).collect();
        let key = |i: usize| pair_key(&wanted[i].1.0, false);
        for spread in [false, true] {
            let bytes = |k: usize| 100 - k;
            let bytes = (!spread).then_some(&bytes as &dyn Fn(usize) -> usize);
            let (costs, gate) = PairGate::of(&wanted, &missing, &[key(0), key(0), key(2), key(0)], 4, &|_| 100, bytes);
            assert_eq!(costs, [100, AGAIN, 100, AGAIN]);
            assert_eq!([gate.take(), gate.take(), gate.take()], [Some((0, true)), Some((2, true)), None]);
            gate.finished(0);
            let mut rest = [gate.take(), gate.take()];
            rest.sort();
            assert_eq!((rest, gate.take()), ([Some((1, false)), Some((3, false))], None));
            // By their hashes alone two threads have the twins at once.
            let (costs, gate) = PairGate::new(&wanted, &missing, 4, &|_| 100, bytes);
            assert_eq!(costs, [100, 100, 100, AGAIN]);
            assert!([gate.take(), gate.take()].contains(&Some((1, true))));
        }
    }
}

#[cfg(test)]
#[path = "prepare_tests.rs"]
mod tests;
