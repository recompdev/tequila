// SPDX-License-Identifier: GPL-3.0-or-later
//! Fills the Fast-Stream Cache before play: every texture of every texture file of the game, as [`gdeflate_bridge`] keeps them while the game runs.
//!
//! In play the engine names a texture by its file and its place there, and describes it to its device; the levels are laid out, packed and kept under
//! a key of those. All of that is known without the engine: the file by [`pools`], the place by the file's directory, and the description from the
//! two words the directory has of the texture ([`described`]). The key, the layout, the packing and the store are the ones of play.
//!
//! What play does not keep is left out here too: cubes, arrays, volumes, levels of more than 32 MiB, and the one texture the engine's processor
//! reads. What is there already is passed over, so that a run that was stopped goes on where it was.
//!
//! A store with a cap is filled up to it and nothing is dropped for that: first what is seen everywhere, last what belongs to one place ([`ORDER`]).
//! In the end the first of it counts as used last, so that in play the textures of a place take the room of others of their kind before that of those.
//!
//! The walk over the files is from EngineHook's `prewarm` (`crates/enginehook-adapter/src/dstorage/texture_store/{ttpf,walk,prewarm}.rs`,
//! `SavageCore/EngineHook`, GPL-3.0-or-later); see `ATTRIBUTION.md`.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use larp_formats::texture::Layout;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::fast_codec::{Encoder, Format};
use super::files_tiles::{self as tiles, Key, Read};
use super::gdeflate_bridge as bridge;
use super::gdeflate_loader::dstorage_dir;
use super::gdeflate_store::{Mode, Reader, Refused, Store};
use crate::system::pools::{self, Entry, Pool, Unpacker};

/// The engine's description of a texture (14 bytes), made of the two words its directory has of it, as the registration of the file makes it
/// (0x1451FB680, with 0x14501F4A0 for what is the same for every texture).
fn compact([a, b]: [u64; 2]) -> [u8; 14] {
    // (Which of two ways the texture lies in memory.)
    let large = a & 0x0700_0000_0000_0000 == 0 && b & 0x0018_0000_0000_0000 == 0;
    let format = (a >> 35 & 0x7F) as u8;
    let short = |v: u64| (v as u16).to_le_bytes();
    let [w0, w1] = short((a & 0x3FFF) + 1);
    let [h0, h1] = short((a >> 14 & 0x3FFF) + 1);
    let [d0, d1] = short((a >> 42 & 0x7FF) + 1);
    let kind = (a >> 53 & 3) as u8;
    let levels = ((a >> 32 & 7) + (a >> 28 & 0xF)) as u8;
    let stencil = matches!(format, 20 | 118);
    let flags = u8::from(stencil) | 0x40 | u8::from(large) << 4;
    let more = (a >> 48) as u8 & 0x80 | (a >> 54) as u8 & 0x40;
    [w0, w1, h0, h1, d0, d1, kind, format, if large { 9 } else { 5 }, 0, levels, u8::from(depth(format)), flags, more]
}

/// The formats the engine takes for depth.
fn depth(format: u8) -> bool {
    matches!(format, 20 | 40 | 55 | 118)
}

/// A description as the engine gives it to its device for a texture of its files (0x144ECC940, for a binding of 8 and with the swizzle allowed), in
/// the words of the console's `D3D12_RESOURCE_DESC`.
fn console(d: &[u8; 14]) -> Key {
    let short = |at: usize| u32::from(u16::from_le_bytes([d[at], d[at + 1]]));
    let (mut width, mut height, slices) = (short(0), short(2), short(4));
    let dimension = match d[6] {
        0 => 2,
        3 => 4,
        _ => 3,
    };
    if d[6] == 0 {
        height = 1;
    }
    let format = match d[7] {
        55 => 53,
        20 => 19,
        40 => 39,
        other => u32::from(other),
    };
    if matches!(d[7], 70..=84 | 94..=99 | 121..=124) {
        (width, height) = (width.next_multiple_of(4), height.next_multiple_of(4));
    }
    let layout = if d[12] & 0x10 != 0 { 0x10A } else { 0x100 | u32::from(d[8]) };
    let flags = if depth(d[7]) { 0 } else { 0x30_0000 };
    [dimension, 0, 0, 0, width, 0, height, slices | u32::from(d[10]) << 16, format, 1, 0, layout, flags, 0]
}

/// What play describes a texture of a file's directory by, as the store's keys have it.
pub(super) fn described(entry: &Entry) -> Key {
    tiles::key(&console(&compact(entry.words)))
}

/// The folders under `data/ttdb` in the order they are made: what is seen everywhere before what is seen in one place.
const ORDER: [&str; 11] = ["graphics", "lighting", "vfx", "ui", "vehicles", "weapons", "peds", "props", "interiors", "maps", "terrain"];

/// Where a file comes in [`ORDER`]. One in no folder of those (there is one, of loose textures) comes last.
fn rank(path: &Path) -> usize {
    let mut folders = path.components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).skip_while(|part| part != "ttdb").skip(1);
    let folder = folders.next().unwrap_or_default();
    ORDER.iter().position(|name| *name == folder).unwrap_or(ORDER.len())
}

/// What is asked for.
pub struct Options {
    /// The game's folder.
    pub game: PathBuf,
    /// The folder of what can be made again. The store lies there, or where `LARP_PC_GDEFLATE_DIR` says.
    pub cache: PathBuf,
    /// Only the files with this in their path.
    pub only: Option<String>,
    /// So many files at most.
    pub most: Option<usize>,
}

/// How far it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub files: usize,
    pub files_done: usize,
    /// Bytes as they are unpacked, of everything: how far it is goes by these.
    pub bytes: u64,
    pub bytes_done: u64,
    pub textures: u64,
    pub textures_done: u64,
    /// Levels packed and handed to the store, and those that were there.
    pub made: u64,
    pub there: u64,
    /// Textures with something that could not be read or packed.
    pub failed: u64,
    /// Bytes packed now.
    pub packed: u64,
    /// With a cap: what the store has of it, and what it takes at the most before it would drop something.
    pub room: Option<(u64, u64)>,
    pub elapsed: Duration,
    pub left: Option<Duration>,
}

/// How it ended, where it did not fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Finished,
    /// The store has as much as its cap allows.
    Full,
    /// Somebody stopped it. What was made is kept.
    Stopped,
}

/// A texture to be made.
struct Texture {
    pool: usize,
    index: u32,
    at: u64,
    key: Key,
    image: Arc<Layout>,
    bytes: u64,
}

/// The count of what all threads did.
#[derive(Default)]
struct Counts {
    bytes: AtomicU64,
    textures: AtomicU64,
    made: AtomicU64,
    there: AtomicU64,
    failed: AtomicU64,
    packed: AtomicU64,
    /// Of `bytes`, those that were not there already.
    worked: AtomicU64,
}

/// What a byte of a texture takes once packed, at the least: less room than that for what is missing is clearly too little. (Measured
/// on files of maps, people, interiors and terrain it is about a half, and all of the game is 150 GB unpacked.)
const LEAST: f64 = 0.4;
/// What the store leaves free of a drive.
const KEPT_FREE: u64 = 4 << 30;
const GB: f64 = 1e9;

/// Makes what is missing of the store. `stop` is asked now and then, and `tell` told how far it is, both on this thread.
pub fn run(options: &Options, stop: impl Fn() -> bool, tell: impl FnMut(&Progress)) -> Result<Ended, String> {
    // (Nobody said how much: then somebody asked for it here, by hand.)
    let mode = std::env::var_os("LARP_PC_GDEFLATE_GB").map_or(Mode::Full, |_| Mode::asked());
    if mode == Mode::Off {
        return Err("the Fast-Stream Cache is off".into());
    }
    let mods = crate::mods::of_textures(&options.game);
    if !mods.is_empty() {
        return Err(format!(
            "mods that change the game's textures are on, and the Fast-Stream Cache stays off with them: {}. Turn them off and try again",
            mods.join(", ")
        ));
    }
    let format = Format::asked();
    let codecs = dstorage_dir().filter(|dir| Encoder::open(format, dir).is_some()).ok_or("DirectStorage's dstorage.dll and dstoragecore.dll are not there")?;
    let threads = thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2).max(1));
    fill(options, mode, format, &bridge::store_dir(&options.cache), threads, free, stop, tell, || {
        let mut codec = Encoder::open(format, &codecs)?;
        // (As hard as in play.)
        Some(move |raw: &[u8]| codec.compress(raw, -1).map_err(|e| e.to_string()))
    })
}

fn free(dir: &Path) -> Option<u64> {
    super::gdeflate_store::free_space(dir)
}

fn fill<P: FnMut(&[u8]) -> Result<Vec<u8>, String>>(
    options: &Options,
    mode: Mode,
    format: Format,
    dir: &Path,
    threads: usize,
    free: fn(&Path) -> Option<u64>,
    stop: impl Fn() -> bool,
    mut tell: impl FnMut(&Progress),
    packer: impl Fn() -> Option<P> + Sync,
) -> Result<Ended, String> {
    let began = Instant::now();
    let only = options.only.as_deref().map(|only| only.replace('/', "\\").to_lowercase());
    let wanted = |path: &PathBuf| only.as_deref().is_none_or(|only| path.strip_prefix(&options.game).unwrap_or(path).to_string_lossy().to_lowercase().contains(only));
    let mut files: Vec<PathBuf> = pools::files(&options.game).into_iter().filter(wanted).collect();
    files.sort_by_cached_key(|path| rank(path));
    files.truncate(options.most.unwrap_or(usize::MAX));
    if files.is_empty() {
        return Err(format!("there are no texture files{} in {}", only.map_or(String::new(), |only| format!(" named `{only}`")), options.game.display()));
    }
    let pools = files.iter().map(|path| Pool::open(&options.game, path)).collect::<Result<Vec<_>, _>>()?;
    let (textures, mut waiting) = textures(&pools);

    let store = Store::open(dir, mode)
        .map_err(|e| match e.raw_os_error() {
            Some(32 | 33) => "the Fast-Stream Cache is in use. Close the game and try again".to_owned(),
            _ => format!("{}: {e}", dir.display()),
        })?
        .ok_or("there is no store")?;
    let all: u64 = textures.iter().map(|t| t.bytes).sum();
    // (What the store has of files that are not asked for now only makes this more cautious the other way: it starts, and the drive's room is looked
    // at again with every payload.)
    // (A store of a larger cap than now has come under this one's behind that.)
    store.flush().map_err(|e| format!("{}: {e}", dir.display()))?;
    let (room, before) = (store.room(), store.stats().on_disk);
    let needed = ((all as f64 * LEAST) as u64).saturating_sub(store.stats().live).min(room.unwrap_or(u64::MAX));
    if needed > 0 && let Some(free) = free(dir) && free < needed + KEPT_FREE {
        return Err(format!(
            "there is not enough room on the drive of {}: {:.0} GB are free, and at least {:.0} GB are needed",
            dir.display(),
            free as f64 / GB,
            (needed + KEPT_FREE) as f64 / GB
        ));
    }

    let (counts, next, halt) = (Counts::default(), AtomicUsize::new(0), AtomicBool::new(false));
    let cap = room.map(|most| Cap { most, taken: AtomicU64::new(0), full: AtomicBool::new(false) });
    let left: Vec<AtomicU64> = waiting.drain(..).map(AtomicU64::new).collect();
    let why = Mutex::new(None::<String>);
    let fail = |reason: String| {
        why.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(reason);
        halt.store(true, Release);
    };
    let said = AtomicU64::new(0);
    let work = || {
        // (A test does not wait for everything else this PC does.)
        if !cfg!(test) {
            // SAFETY: this thread's own priority.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        }
        let (Some(pack), Ok(by)) = (packer(), Unpacker::new()) else { return fail("the textures cannot be packed or unpacked".into()) };
        let mut worker = Worker { format, store: &store, reader: store.reader(), counts: &counts, halt: &halt, cap: cap.as_ref(), pack, by, tiled: Vec::new(), laid: Vec::new() };
        while !halt.load(Acquire) {
            let Some(texture) = textures.get(next.fetch_add(1, Relaxed)) else { break };
            let pool = &pools[texture.pool];
            match worker.texture(pool, texture) {
                Ok(true) => {}
                // (Stopped within it.)
                Ok(false) => break,
                Err(why) => {
                    counts.failed.fetch_add(1, Relaxed);
                    if said.fetch_add(1, Relaxed) < 20 {
                        tracing::warn!("Fast-Stream Cache: texture {} of {} is left out: {why}", texture.index, pool.name);
                    }
                }
            }
            counts.bytes.fetch_add(texture.bytes, Relaxed);
            counts.textures.fetch_add(1, Relaxed);
            left[texture.pool].fetch_sub(1, Relaxed);
        }
    };
    let now = || {
        let mut p = Progress {
            files: pools.len(),
            files_done: left.iter().filter(|left| left.load(Relaxed) == 0).count(),
            bytes: all,
            bytes_done: counts.bytes.load(Relaxed),
            textures: textures.len() as u64,
            textures_done: counts.textures.load(Relaxed),
            made: counts.made.load(Relaxed),
            there: counts.there.load(Relaxed),
            failed: counts.failed.load(Relaxed),
            packed: counts.packed.load(Relaxed),
            // (Full is when the next one does not fit, which is a little before the last byte.)
            room: cap.as_ref().map(|cap| (before + if cap.full.load(Relaxed) { cap.most } else { cap.taken.load(Relaxed) }, before + cap.most)),
            elapsed: began.elapsed(),
            left: None,
        };
        let worked = counts.worked.load(Relaxed);
        if p.elapsed > Duration::from_secs(10) && worked > 1 << 30 {
            let left = all.saturating_sub(p.bytes_done) as f64 * p.elapsed.as_secs_f64() / worked as f64;
            let taken = cap.as_ref().map(|cap| (cap.most, cap.taken.load(Relaxed))).filter(|(_, taken)| *taken > 0);
            let full = taken.map_or(f64::MAX, |(most, taken)| most.saturating_sub(taken) as f64 * p.elapsed.as_secs_f64() / taken as f64);
            p.left = Some(Duration::from_secs_f64(left.min(full)));
        }
        p
    };
    let refused = store.stats().refused;
    let mut stopped = false;
    thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|n| thread::Builder::new().name(format!("fast-stream {n}")).spawn_scoped(scope, work)).collect();
        if workers.iter().all(Result::is_err) {
            fail("no thread could be started".into());
        }
        tell(&now());
        while workers.iter().flatten().any(|worker| !worker.is_finished()) {
            thread::sleep(Duration::from_millis(100));
            if !stopped && stop() {
                stopped = true;
                halt.store(true, Release);
            }
            // (The store takes what it is given and gives up what the drive does not take: nothing that comes after is kept either.)
            if store.stats().refused > refused {
                halt.store(true, Release);
            }
            tell(&now());
        }
    });
    if cap.is_some() {
        // What the store drops first in play is what was used longest ago. So far that is what was made first.
        let mut reader = store.reader();
        for t in textures.iter().rev() {
            for level in 0..t.image.desc.mips {
                let _ = reader.find(&bridge::pool_key(format, &pools[t.pool].id, t.index, &t.key, level));
            }
        }
    }
    // Everything handed over is on the drive behind this, also after a stop.
    let flushed = store.flush();
    let stats = store.stats();
    tell(&now());
    drop(store);
    if let Some(why) = why.into_inner().unwrap_or_else(PoisonError::into_inner) {
        return Err(why);
    }
    if stats.refused > refused || flushed.is_err() {
        let why = flushed.err().map_or_else(|| "the drive did not take it".into(), |e| match e.kind() {
            std::io::ErrorKind::StorageFull => "the drive is full".to_owned(),
            _ => e.to_string(),
        });
        return Err(format!("the Fast-Stream Cache in {} could not be written any further: {why}. What was made is kept", dir.display()));
    }
    let full = cap.is_some_and(|cap| cap.full.into_inner());
    Ok(if full { Ended::Full } else if stopped { Ended::Stopped } else { Ended::Finished })
}

/// The textures of `pools` that play would keep, in the order they lie in their files, and how many of each file.
fn textures(pools: &[Pool]) -> (Vec<Texture>, Vec<u64>) {
    let read_back = larp_game::mips::mips(crate::title::BUILD).map(|m| m.globals.readback_hash);
    let mut layouts: HashMap<Key, Option<(Arc<Layout>, u64)>> = HashMap::new();
    let (mut all, mut counts) = (Vec::new(), Vec::new());
    for (pool, file) in pools.iter().enumerate() {
        let first = all.len();
        for (index, entry) in file.entries.iter().enumerate() {
            if Some(entry.name) == read_back {
                continue;
            }
            let key = described(entry);
            let known = layouts.entry(key).or_insert_with(|| {
                let image = tiles::layout(&key).filter(|image| bridge::eligible_layout(&key, image))?;
                let bytes = (0..image.desc.mips).filter_map(|level| bridge::stored_len(&image, level)).map(u64::from).sum();
                Some((Arc::new(image), bytes))
            });
            if let Some((image, bytes)) = known.as_ref().filter(|(_, bytes)| *bytes > 0) {
                all.push(Texture { pool, index: index as u32, at: entry.at(), key, image: image.clone(), bytes: *bytes });
            }
        }
        all[first..].sort_by_key(|t| t.at);
        counts.push((all.len() - first) as u64);
    }
    (all, counts)
}

/// What fits into a store with a cap.
struct Cap {
    most: u64,
    taken: AtomicU64,
    full: AtomicBool,
}

/// What a thread works with.
struct Worker<'a, P> {
    format: Format,
    store: &'a Store,
    reader: Reader,
    counts: &'a Counts,
    halt: &'a AtomicBool,
    cap: Option<&'a Cap>,
    pack: P,
    by: Unpacker,
    tiled: Vec<u8>,
    laid: Vec<u8>,
}

impl<P: FnMut(&[u8]) -> Result<Vec<u8>, String>> Worker<'_, P> {
    /// Hands the store what it lacks of a texture. `false`: stopped before the end.
    fn texture(&mut self, pool: &Pool, t: &Texture) -> Result<bool, String> {
        let image = &*t.image;
        let wanted = (0..image.desc.mips).filter(|&level| bridge::stored_len(image, level).is_some());
        let keyed = wanted.map(|level| (level, bridge::pool_key(self.format, &pool.id, t.index, &t.key, level)));
        let (there, missing): (Vec<_>, Vec<_>) = keyed.partition(|(_, key)| self.reader.find(key).is_some());
        self.counts.there.fetch_add(there.len() as u64, Relaxed);
        // The coarser levels lie before the finer ones.
        let Some(end) = missing.iter().map(|&(level, _)| tiles::place(image, level, 0).1).max() else { return Ok(true) };
        pool.read(t.at, end, &mut self.tiled, &mut self.by)?;
        let read = Read { bytes: &self.tiled, offset: 0, image, shift: 0 };
        let mut wrong = None;
        // The coarser ones first, as in play: with them alone the texture is found as long as no finer one is asked for.
        for (level, key) in missing.into_iter().rev() {
            if self.halt.load(Acquire) {
                return Ok(false);
            }
            let raw = match bridge::lay_mip(&read, level, &mut self.laid) {
                Ok(Some(raw)) => raw,
                Ok(None) => {
                    wrong = Some(format!("level {level} is not all there"));
                    continue;
                }
                Err(_) => return Err("the PC has no memory left for it".into()),
            };
            let mut packed = (self.pack)(&self.laid)?;
            let bytes = packed.len() as u64;
            if let Some(cap) = self.cap {
                let takes = Store::takes(packed.len());
                if cap.taken.fetch_update(Relaxed, Relaxed, |taken| Some(taken + takes).filter(|&all| all <= cap.most)).is_err() {
                    cap.full.store(true, Release);
                    self.halt.store(true, Release);
                    return Ok(false);
                }
            }
            // (Unlike play this waits for the drive.)
            loop {
                match self.store.put(key, raw, packed) {
                    Ok(()) => break,
                    Err((Refused::Busy, back)) if !self.halt.load(Acquire) => {
                        packed = back;
                        thread::sleep(Duration::from_millis(3));
                    }
                    Err((Refused::Busy, _)) => return Ok(false),
                    Err((why, _)) => return Err(format!("the store does not take level {level}: {why:?}")),
                }
            }
            self.counts.made.fetch_add(1, Relaxed);
            self.counts.packed.fetch_add(bytes, Relaxed);
            self.counts.worked.fetch_add(u64::from(raw), Relaxed);
        }
        wrong.map_or(Ok(true), Err)
    }
}

// ---- The program's side of it -------------------------------------------------------------------------------------------------------------

/// In the folder this names the launcher reads how far it is, and leaves word when the player cancels (`apps/larp/src/native/window.rs`).
const EMBED_ENV: &str = "TEQUILA_NATIVE_EMBED_DIR";
/// The exit code of a run that was stopped.
pub const STOPPED: u8 = 3;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// `tequila-native prebuild-fast-stream`: [`run`] with its progress on this process' output and in the launcher, until it is done, the player cancels
/// there, or somebody presses Ctrl+C here. Answers the exit code.
pub fn command(only: Option<String>, most: Option<usize>) -> u8 {
    larp_core::logging::init();
    unsafe extern "system" fn interrupted(_: u32) -> i32 {
        INTERRUPTED.store(true, Release);
        1
    }
    // SAFETY: a function of the kind it takes, which only stores.
    unsafe { SetConsoleCtrlHandler(Some(interrupted), 1) };
    let shown = Shown::new(std::env::var_os(EMBED_ENV).filter(|dir| !dir.is_empty()).map(PathBuf::from));
    let came = larp_core::Config::load().map_err(|e| format!("{e:#}")).and_then(|config| {
        let game = config.game_dir.ok_or("LARP_GAME_DIR does not name the game's folder")?;
        let (mut last, mut said) = (Progress::default(), (None, Instant::now()));
        let ended = run(&Options { game, cache: config.cache_dir, only, most }, || shown.cancelled(), |p| {
            last = *p;
            shown.show(p);
            let part = (fraction(p) * 1000.0) as u64;
            if said.0 != Some(part) && (said.0.is_none() || said.1.elapsed() > Duration::from_secs(1)) {
                said = (Some(part), Instant::now());
                print(&line(p));
            }
        })?;
        print(&line(&last));
        Ok((ended, last))
    });
    shown.clear();
    let code = match came {
        Ok((ended, last)) => {
            let what = match ended {
                Ended::Finished => "is complete",
                Ended::Full => "is full up to its size",
                Ended::Stopped => "was stopped, and goes on from here the next time",
            };
            print(&format!(
                "Fast-Stream Cache: it {what}. {} levels made ({:.2} GB), {} were there, {} textures left out, {} s",
                last.made,
                last.packed as f64 / GB,
                last.there,
                last.failed,
                last.elapsed.as_secs()
            ));
            if ended == Ended::Stopped { STOPPED } else { 0 }
        }
        Err(why) => {
            let _ = writeln!(std::io::stderr(), "Error: {why}");
            1
        }
    };
    code
}

/// (A console that is gone is no reason to stop.)
fn print(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

/// How much of it is done. With a cap it is over when everything is there or nothing more fits, whichever comes first.
fn fraction(p: &Progress) -> f64 {
    let of = |done: u64, all: u64| done.min(all) as f64 / all.max(1) as f64;
    of(p.bytes_done, p.bytes).max(p.room.map_or(0.0, |(has, most)| of(has, most)))
}

fn percent(p: &Progress) -> u64 {
    (fraction(p) * 100.0) as u64
}

/// What the launcher reads as the progress of a job of its own.
fn line(p: &Progress) -> String {
    format!("PROGRESS {}/1000 Pre-building the Fast-Stream Cache, {} %, {}", (fraction(p) * 1000.0) as u64, percent(p), written(p))
}

fn written(p: &Progress) -> String {
    let mut text = format!("{:.1} GB written", p.packed as f64 / GB);
    if let Some(left) = p.left.filter(|_| fraction(p) < 1.0) {
        text += &match left.as_secs().div_ceil(60) {
            0 | 1 => ", about a minute left".to_owned(),
            minutes => format!(", about {minutes} min left"),
        };
    }
    text
}

/// The launcher's view of it.
struct Shown {
    dir: Option<PathBuf>,
    at: Mutex<Option<Instant>>,
}

impl Shown {
    fn new(dir: Option<PathBuf>) -> Shown {
        if let Some(dir) = &dir {
            let _ = std::fs::create_dir_all(dir);
        }
        Shown { dir, at: Mutex::new(None) }
    }

    fn cancelled(&self) -> bool {
        let asked = |dir: &PathBuf| std::fs::read_to_string(dir.join("action.txt")).is_ok_and(|what| what.trim() == "quit");
        INTERRUPTED.load(Acquire) || self.dir.as_ref().is_some_and(asked)
    }

    fn show(&self, p: &Progress) {
        let Some(dir) = &self.dir else { return };
        let mut at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        if at.is_some_and(|at| at.elapsed() < Duration::from_millis(250)) {
            return;
        }
        *at = Some(Instant::now());
        // (Whole or not at all.)
        let (new, to) = (dir.join("state.tmp"), dir.join("state.json"));
        let _ = std::fs::write(&new, state(p).to_string()).and_then(|()| std::fs::rename(&new, &to));
    }

    fn clear(&self) {
        for name in ["state.json", "state.tmp", "action.txt"] {
            if let Some(dir) = &self.dir {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
    }
}

fn state(p: &Progress) -> serde_json::Value {
    serde_json::json!({
        "phase": "fast-stream",
        "title": "Pre-building Fast-Stream Cache",
        "about": "Made once from your own game files. Cancel any time: what is made is kept, and the next run resumes there.",
        "stepLine": format!("Texture files: {} of {}", p.files_done, p.files),
        "countLine": format!("{} %, {}", percent(p), written(p)),
        "doingLine": format!("Textures: {} of {}. Levels converted: {}. Already there: {}.", p.textures_done, p.textures, p.made, p.there),
        "percent": percent(p),
        "indeterminate": p.textures_done == 0,
        "canPlayNow": false,
        "playLabel": "",
        "playAbout": "",
        "begins": false,
        "hastens": false,
    })
}

#[cfg(test)]
#[path = "gdeflate_prebuild_tests.rs"]
mod tests;
