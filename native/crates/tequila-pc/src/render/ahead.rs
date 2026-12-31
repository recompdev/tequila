//! Pipelines made before they are drawn with (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! The engine creates every pipeline it has while it starts, some 84,000, and draws with a few thousand of them. Which, it says when it
//! draws; then it is late, because a first compile takes a fifth of a second and more. So what is drawn with is written down
//! ([`Drawn`]), and the next start makes that at once, as much of it as may stay ([`super::pipelines::KEPT`]), what was drawn with last first.
//! The rest is a step of its own ([`super::prepare`]), as other games of the PC have it: everything is compiled once and kept on disk
//! ([`super::compiled`]), and from there a pipeline takes some thousandths of a second.
use std::collections::{HashSet, VecDeque};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::hash::{BuildHasherDefault, Hasher};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::compiled::{NAMELESS, Name, name};
use super::created;
use super::desc::Pipeline;
use super::fast::{Map, Sum};
use super::pipelines::{key_into, with_key};
use super::slow::{self, On};

const FILE: &str = "drawn.bin";
/// In front of the file. Behind it each pipeline: the length of the engine's description (u32), whether it was drawn with the quad mask
/// (u32), a sum of the description (u64), and the description ([`created`]). Between them, in the same form, lists of what was drawn with in the
/// minutes before ([`USED`]).
const TAG: &[u8; 8] = b"HPCDRAW1";
const BEFORE: usize = 16;
/// Where others say whether with the quad mask: this is a list of names, behind [`NAMES`].
const USED: u32 = 2;
/// (No description begins like this: a version of this program that knows no such lists passes over them.)
const NAMES: [u8; 16] = [0xff; 16];
/// With more than this of lists in it the file is written anew at a start: in the order they say, without them.
const LISTS: usize = 256 << 10;
const WAITING: usize = 1024;
type Set<T> = HashSet<T, BuildHasherDefault<Sum>>;

/// Backends with fixed bias have no shared shadow states. Where the renderer supports
/// dynamic bias, its inherent `Pipelines::listed` takes precedence, including the
/// device check and the player's choice. Never infer support from the list on disk.
#[allow(dead_code)]
trait FixedBias {
    fn listed(&self, _: &Pipeline) -> bool { false }
}

impl FixedBias for super::pipelines::Pipelines {}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StateScan {
    Descriptions,
    Fixed,
    Listed,
}

thread_local! {
    // The one startup producer calls Programs::ahead, often_split and preload::likely
    // in turn. Keep its device choice there, away from trials and other devices.
    static PRELOAD: std::cell::Cell<StateScan> = const { std::cell::Cell::new(StateScan::Descriptions) };
}

impl StateScan {
    pub(super) fn for_device(pipelines: &super::pipelines::Pipelines) -> Self {
        if !super::programs::state_scan() {
            return Self::Descriptions;
        }
        // Query the key policy once, without asking the driver to make anything.
        let mut g = created::plain();
        g.rasterizer.DepthBiasClamp = 1.0;
        let shadow = Pipeline { graphics: Some(g), vertex: Some(1), mesh: None, compute: None, pixel: None, form: 0 };
        if pipelines.listed(&shadow) { Self::Listed } else { Self::Fixed }
    }

    pub(super) fn begin_preload(self) {
        PRELOAD.set(self);
    }

    /// Use a representative which itself has a dynamic bias. A fixed, zero-bias
    /// pipeline must never compare equal to it. Leave every original description
    /// intact for the maker, the recorder and the lists of what was drawn with.
    fn shadow(self, p: &Pipeline, quad: bool) -> Option<Name> {
        if self != Self::Listed {
            return None;
        }
        let g = p.graphics.as_ref()?;
        let r = &g.rasterizer;
        if r.DepthBiasClamp == 0.0 || !r.DepthBiasClamp.is_finite() || !r.SlopeScaledDepthBias.is_finite() {
            return None;
        }
        let steps = super::formats::depth_bias(g.depth_format, r.DepthBias);
        if f64::from(steps as f32) != f64::from(steps) {
            return None;
        }
        let mut shape = p.clone();
        let r = &mut shape.graphics.as_mut()?.rasterizer;
        r.DepthBias = 0;
        r.DepthBiasClamp = 1.0;
        r.SlopeScaledDepthBias = 0.0;
        Some(name_of(&shape, quad))
    }

    fn name(self, p: &Pipeline, quad: bool) -> Name {
        self.shadow(p, quad).unwrap_or_else(|| name_of(p, quad))
    }

    /// Said and frequent_split have already excluded repeated description names.
    /// Only shared shadows can still occur twice, including across those lists.
    pub(super) fn first_shadow(self) -> impl FnMut(&Wanted) -> bool {
        let mut seen = Set::default();
        move |(p, quad)| self.shadow(p, *quad).is_none_or(|name| seen.insert(name))
    }
}

/// What was drawn with on Tequila's own long drives through the map, by the classic version and this one: names ([`name_of`]) and nothing else, sixteen
/// bytes each, what was drawn with in the most runs in front. Whoever goes somewhere new, and fast, would wait for the disk at every other street
/// without it. (Written by the test `what_was_drawn_with_is_written_down_for_others`. The idea is LarpSandwich Native's `often.bin`, by MochaMishu,
/// GPL-3.0-or-later; the names are our own.)
pub(super) const OFTEN: &[u8] = include_bytes!("../often.bin");

/// Slow first draws on drives in 0.8.1 and 0.8.2-rc3. These are in the engine's catalog, outside met.bin.
/// Reports identify programs, not render states. Match whole descriptions from this pack only.
fn driving(of: &Pipeline, guard: bool) -> bool {
    matches!(of.compute, Some(
        0x2208774ed8919ab6 | 0xea2754446fe2e1d0 | 0x5b9f648fb54238f9 | 0x48ecc7b4d0968151 |
        0xd3c2bcd69864ab66 | 0x2c6eff2fd3d967c3 | 0x310a75ecf7e2c0e6 | 0x110e0d0bac2f89a9 | 0xc45fe32380ec2ef4
    )) || matches!(of.mesh.zip(of.pixel), Some(
        (0x7cee7c6ff5849172, 0x498ee7c94137af1e) | (0x7ce179c7fdc9c5a5, 0xde9dbcece5957319) |
        (0x45e0cbf518dc5c63, 0x00ae82eaf8b736cf) | (0xa91e3dccac9371e3, 0x4bd8c059e1821fb5) |
        (0xd204ccad31297203, 0x0bbd357348957443) | (0xd8b0f451c35fe20b, 0x13ed382199e29416) |
        (0x8c93dda029c6155f, 0xf2ea31ff7b7531ab) | (0xc401ba101cb3d828, 0xe4ef8816a8256620) |
        (0xc5d4530b9f0131c8, 0xb7b8a8b5d708beba)
    )) || (guard && matches!(of.mesh.zip(of.pixel), Some(
        // RC3 disk hits on first draw: 196 ms and 21 ms. Both used the ordinary pixel stage.
        (0x00fbb3129528954a, 0xb1562aaf361bf3d5) | (0x564f01913edd3343, 0x2f713af317cbcab7)
    )))
}

/// Behind this PC's own draws, put known stalls and late-created states before the general
/// frequency list. Only use descriptions present in `all` (including prepare's pack-filtered met).
pub(super) fn often<'a>(names: &[u8], all: impl IntoIterator<Item = &'a Pipeline>, drawn: &[Wanted]) -> Vec<Wanted> {
    let (mut priority, others) = often_split(names, all, drawn);
    priority.extend(others);
    priority
}

/// Like [`often`], keeping driving-stall and `met.bin` priority entries separate from the general `often.bin`
/// list so startup queues them before speculative compute programs.
pub(super) fn often_split<'a>(names: &[u8], all: impl IntoIterator<Item = &'a Pipeline>, drawn: &[Wanted]) -> (Vec<Wanted>, Vec<Wanted>) {
    let (mut priority, mut others) = frequent_split(names, all, drawn, super::preload::paced(), super::dlss_inputs::says("LARP_PC_STUTTER_GUARD"));
    // Filter before the caller takes a prefix by the number actually queued.
    if PRELOAD.get() == StateScan::Listed {
        let mut first = StateScan::Listed.first_shadow();
        for of in drawn {
            first(of);
        }
        priority.retain(&mut first);
        others.retain(first);
    }
    (priority, others)
}

#[cfg(test)]
fn frequent<'a>(names: &[u8], all: impl IntoIterator<Item = &'a Pipeline>, drawn: &[Wanted], pace: bool) -> Vec<Wanted> {
    let (mut priority, others) = frequent_split(names, all, drawn, pace, true);
    priority.extend(others);
    priority
}

fn frequent_split<'a>(names: &[u8], all: impl IntoIterator<Item = &'a Pipeline>, drawn: &[Wanted], pace: bool, guard: bool) -> (Vec<Wanted>, Vec<Wanted>) {
    let names = names.as_chunks::<16>().0;
    let mut place = Map::with_capacity_and_hasher(names.len(), Default::default());
    let met = if pace { created::met() } else { &[] };
    place.extend(names.iter().enumerate().map(|(i, n)| (Name::from_le_bytes(*n), met.len() + i)));
    place.extend(met.iter().enumerate().map(|(i, of)| (name_of(of, false), i)));
    // The scan visits both forms of tens of thousands of descriptions. Only matches need owned storage.
    let mut bytes = Vec::with_capacity(1024);
    let mut lookup = |of: &Pipeline, quad| {
        key_into(of, quad, &mut bytes);
        name(NAMELESS, &bytes)
    };
    let mut drives = Set::default();
    for (of, quad) in drawn {
        let key = lookup(of, *quad);
        place.remove(&key);
        if pace && !quad && driving(of, guard) {
            drives.insert(key);
        }
    }
    let mut found = Vec::with_capacity(place.len());
    for of in all {
        if !pace && place.is_empty() {
            break;
        }
        for quad in [false, true] {
            if quad && of.compute.is_some() {
                continue;
            }
            let key = lookup(of, quad);
            let listed = place.remove(&key);
            if pace && !quad && driving(of, guard) && drives.insert(key) {
                found.push((0, true, (of.clone(), quad)));
            } else if let Some(i) = listed {
                found.push((i + 1, i < met.len(), (of.clone(), quad)));
            }
        }
    }
    found.sort_by_key(|(i, _, _)| *i);
    let (mut priority, mut others) = (Vec::new(), Vec::new());
    for (_, is_priority, of) in found {
        if is_priority {
            priority.push(of);
        } else {
            others.push(of);
        }
    }
    (priority, others)
}

/// The compute programs of `all` that are not in `drawn`, in the order of [`OFTEN`], those it does not have last.
pub(super) fn rest_of_compute(all: Vec<Pipeline>, drawn: &[Wanted]) -> Vec<Wanted> {
    let drawn: HashSet<Name> = drawn.iter().map(|(of, quad)| name_of(of, *quad)).collect();
    let place: std::collections::HashMap<Name, usize> = OFTEN.as_chunks::<16>().0.iter().enumerate().map(|(i, n)| (Name::from_le_bytes(*n), i)).collect();
    let mut rest: Vec<(usize, Wanted)> = all
        .into_iter()
        .map(|of| (name_of(&of, false), of))
        .filter(|(name, _)| !drawn.contains(name))
        .map(|(name, of)| (place.get(&name).copied().unwrap_or(usize::MAX), (of, false)))
        .collect();
    rest.sort_by_key(|(place, _)| *place);
    rest.into_iter().map(|(_, of)| of).collect()
}

/// A pipeline, and whether in the form that leaves out pixels of each four.
pub(crate) type Wanted = (Pipeline, bool);

/// What a pipeline is called: by all its description says.
pub(super) fn name_of(of: &Pipeline, quad: bool) -> Name {
    with_key(of, quad, |bytes| name(NAMELESS, bytes))
}

fn sum(words: &[u8]) -> u64 {
    let mut s = Sum::default();
    s.write(words);
    s.finish()
}

enum Entry {
    Pipeline(Box<[u8]>, u32),
    Lately(Box<[Name]>),
}

impl Entry {
    fn bytes(self) -> Vec<u8> {
        match self {
            Self::Pipeline(words, kind) => record(&words, kind),
            Self::Lately(names) => {
                let words: Vec<u8> = NAMES.into_iter().chain(names.iter().flat_map(|n| n.to_le_bytes())).collect();
                record(&words, USED)
            }
        }
    }
}

struct Append {
    entry: Entry,
    /// Only the synchronous rollback waits for the writer.
    done: Option<SyncSender<()>>,
}

/// Only the writer owns the open file. A full queue can cost a warmup hint, never a draw.
pub(crate) struct Drawn {
    known: RwLock<Set<Name>>,
    to_write: Option<SyncSender<Append>>,
    writer: Option<JoinHandle<()>>,
    asynchronous: bool,
    skipped: Arc<AtomicUsize>,
    /// What earlier runs drew with, and its place among that: what was drawn with last has the first.
    before: Map<Name, usize>,
    stands: Mutex<Stands>,
}

/// A form of a pipeline that play asked for and the start had not.
struct Asked {
    when: Instant,
    name: Name,
    /// The same without the quad mask.
    whole: Name,
    quad: bool,
    programs: [Option<u64>; 4],
}

/// Which pipelines stand still at the lock of Windows' file while somebody plays ([`On::Stood`] says only for how long), for the log. They are made one
/// after the other behind the game, and who makes them does not say which it was: so it is one of those named, the more surely the fewer there are.
#[derive(Default)]
struct Stands {
    /// The latest since the last line, and how many there were before them.
    asked: VecDeque<Asked>,
    earlier: usize,
    /// How long all stood that ever did (nanoseconds), as of the last look. None: nobody has looked yet, and what stood was the start's.
    seen: Option<u64>,
    /// In play, and in how many lines.
    all: Duration,
    lines: usize,
}

impl Stands {
    /// So many are named in a line, and so many lines there are in a run.
    const NAMED: usize = 8;
    const LINES: usize = 32;

    fn ask(&mut self, of: Asked) {
        if self.asked.len() == Self::NAMED {
            self.asked.pop_front();
            self.earlier += 1;
        }
        self.asked.push_back(of);
    }

    /// `stood`: how long all did so far. A line, if that is more than at the last look. `tier`: what lists say of one.
    fn look(&mut self, now: Instant, stood: u64, tier: impl Fn(&Asked) -> String) -> Option<String> {
        let more = Duration::from_nanos(stood.saturating_sub(self.seen.replace(stood).unwrap_or(stood)));
        if more.is_zero() {
            return None;
        }
        self.all += more;
        self.lines += 1;
        let (asked, earlier) = (std::mem::take(&mut self.asked), std::mem::take(&mut self.earlier));
        if self.lines > Self::LINES {
            return None;
        }
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let mut line = format!("pipelines from disk stood still at Windows' file for {:.1} ms, {:.1} since play began; ", ms(more), ms(self.all));
        if asked.is_empty() {
            line.push_str("play had asked for none that the start had not");
        } else {
            let _ = write!(line, "of what play had asked for and the start had not, one of {}:", asked.len() + earlier);
        }
        for (i, of) in asked.iter().rev().enumerate() {
            line.push_str(if i == 0 { " " } else { "; " });
            for (stage, hash) in ["cs", "ms", "vs", "ps"].iter().zip(of.programs) {
                let _ = hash.map(|hash| write!(line, "{stage}={hash:016x} "));
            }
            let _ = write!(line, "({}{}, asked for {:.0} ms ago)", if of.quad { "with the quad mask, " } else { "" }, tier(of), ms(now.saturating_duration_since(of.when)));
        }
        if earlier != 0 && !asked.is_empty() {
            let _ = write!(line, "; and {earlier} before these");
        }
        Some(line)
    }
}

/// What a file says: its pipelines as they were met, with the engine's words for each; how many of them stand before each list of names, and which
/// that names; and how much of the file is whole.
#[derive(Default)]
struct Said<'a> {
    met: Vec<(Wanted, &'a [u8])>,
    lists: Vec<(usize, Vec<usize>)>,
    names: Map<Name, usize>,
    whole: usize,
}

/// What a list of [`Drawn`]'s has, as it was met.
#[cfg(test)]
pub(super) fn met_in(have: &[u8]) -> Vec<Wanted> {
    Said::of(have).met.into_iter().map(|(of, _)| of).collect()
}

impl<'a> Said<'a> {
    fn of(have: &'a [u8]) -> Said<'a> {
        let Some(mut rest) = have.strip_prefix(TAG) else { return Said::default() };
        // Variable-length records, usually a graphics description of several hundred bytes.
        let mut said = Said { names: Map::with_capacity_and_hasher(rest.len() / 512, Default::default()), ..Said::default() };
        // (The last one may have been cut short: it is written again when it is drawn with.)
        while let Some((words, kind)) = one(rest) {
            rest = &rest[BEFORE + words.len()..];
            if let Some(names) = words.strip_prefix(&NAMES).filter(|_| kind == USED) {
                let known = |n: &[u8; 16]| said.names.get(&Name::from_le_bytes(*n)).copied();
                said.lists.push((said.met.len(), names.as_chunks::<16>().0.iter().filter_map(known).collect()));
            } else if let Ok(of) = created::pipeline(words) {
                let quad = kind != 0;
                said.names.entry(name_of(&of, quad)).or_insert_with(|| {
                    said.met.push(((of, quad), words));
                    said.met.len() - 1
                });
            }
        }
        said.whole = have.len() - rest.len();
        said
    }

    /// The numbers of the pipelines, first what the next run is likely to want: what was drawn with last, which the last list says, and what was met
    /// after it; then what the lists before that say, the later first; and the rest as it was met.
    fn by_use(&self) -> Vec<usize> {
        let all = self.met.len();
        let mut seen = vec![false; all];
        let after = self.lists.last().map_or(all, |l| l.0);
        let listed = self.lists.iter().rev().enumerate().flat_map(|(i, l)| l.1.iter().copied().chain(if i == 0 { after..all } else { 0..0 }));
        listed.chain(0..all).filter(|&i| !std::mem::replace(&mut seen[i], true)).collect()
    }
}

fn record(words: &[u8], kind: u32) -> Vec<u8> {
    let mut record = Vec::with_capacity(BEFORE + words.len());
    record.extend((words.len() as u32).to_le_bytes());
    record.extend(kind.to_le_bytes());
    record.extend(sum(words).to_le_bytes());
    record.extend(words);
    record
}

/// Puts another file in the place of one, or leaves that.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let beside = path.with_extension("new");
    let mut file = File::create(&beside)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&beside, path)
}

impl Drawn {
    /// The list of a folder, and what stands in it: first what this run is likely to draw with.
    pub(crate) fn open(folder: &Path) -> Result<(Drawn, Vec<Wanted>), String> {
        let path = folder.join(FILE);
        let of = |e: std::io::Error| format!("{}: {e}", path.display());
        std::fs::create_dir_all(folder).map_err(of)?;
        let mut file = OpenOptions::new().write(true).create(true).truncate(false).open(&path).map_err(of)?;
        let have = std::fs::read(&path).map_err(of)?;
        let said = Said::of(&have);
        let order = said.by_use();
        let mut whole = said.whole;
        if said.lists.iter().map(|l| 16 * l.1.len()).sum::<usize>() > LISTS {
            let mut anew = Vec::with_capacity(said.whole);
            anew.extend(TAG);
            for &i in &order {
                anew.extend(record(said.met[i].1, u32::from(said.met[i].0.1)));
            }
            tracing::info!(records = order.len(), bytes = anew.len(), "PC renderer: compacting the list of drawn pipelines");
            drop(file);
            match replace(&path, &anew) {
                Ok(()) => whole = anew.len(),
                Err(why) => tracing::warn!("PC renderer: {}: {why}; it stays as it is", path.display()),
            }
            file = OpenOptions::new().write(true).open(&path).map_err(of)?;
        }
        file.set_len(whole as u64).and_then(|()| file.seek(SeekFrom::End(0))).map_err(of)?;
        if whole == 0 {
            file.write_all(TAG).map_err(of)?;
        }
        let known = said.names.keys().copied().collect();
        let mut place = vec![0; order.len()];
        order.iter().enumerate().for_each(|(at, &i)| place[i] = at);
        let before = said.names.iter().map(|(name, &i)| (*name, place[i])).collect();
        let (to_write, waiting) = sync_channel::<Append>(WAITING);
        let skipped = Arc::<AtomicUsize>::default();
        let missed = skipped.clone();
        let write = move || {
            for append in waiting {
                let count = missed.swap(0, Relaxed);
                if count != 0 {
                    tracing::warn!(count, "PC renderer: drawn.bin queue full, missed warmup hints");
                }
                if let Err(why) = file.write_all(&append.entry.bytes()) {
                    // A short record must remain last so the next open can repair it.
                    tracing::warn!(%why, "PC renderer: stopped writing drawn.bin");
                    break;
                }
                if let Some(done) = append.done {
                    let _ = done.send(());
                }
            }
        };
        let writer = std::thread::Builder::new().name("pipelines drawn".into()).spawn(write).map_err(of)?;
        let drawn = Drawn {
            known: RwLock::new(known),
            to_write: Some(to_write),
            writer: Some(writer),
            asynchronous: super::dlss_inputs::says("LARP_PC_DRAWN_ASYNC"),
            skipped,
            before,
            stands: Mutex::default(),
        };
        Ok((drawn, order.iter().map(|&i| said.met[i].0.clone()).collect()))
    }

    fn append(&self, entry: Entry) -> bool {
        let Some(writer) = self.to_write.as_ref() else {
            tracing::warn!("PC renderer: drawn.bin is closed already, missed a warmup hint");
            return false;
        };
        if !self.asynchronous {
            let (done, written) = sync_channel(1);
            return writer.send(Append { entry, done: Some(done) }).is_ok() && written.recv().is_ok();
        }
        match writer.try_send(Append { entry, done: None }) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.skipped.fetch_add(1, Relaxed);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Something is drawn with a pipeline. `words`: how the engine described it. Whether nobody ever drew with it.
    pub(crate) fn note(&self, of: &Pipeline, quad: bool, words: &[u8]) -> bool {
        let name = name_of(of, quad);
        if super::frames::world_drawn() && super::preload::knows() {
            self.asks(of, quad, name);
        }
        if self.known.read().unwrap_or_else(PoisonError::into_inner).contains(&name) {
            return false;
        }
        if !self.known.write().unwrap_or_else(PoisonError::into_inner).insert(name) {
            return false;
        }
        if !self.append(Entry::Pipeline(words.into(), u32::from(quad))) {
            // Allow a subsequent observation to retry after a burst.
            self.known.write().unwrap_or_else(PoisonError::into_inner).remove(&name);
        }
        true
    }

    /// Somebody plays, and one of the engine's objects is drawn with for the first time, or with the quad mask for the first time. With the whole form
    /// the other one is asked for, too, where that may fade ([`super::programs::Programs`]).
    fn asks(&self, of: &Pipeline, quad: bool, name: Name) {
        self.look();
        let fades = (!quad && may_fade(of)).then(|| (name_of(of, true), true));
        let whole = if quad { name_of(of, false) } else { name };
        for (name, quad) in [(name, quad)].into_iter().chain(fades) {
            if super::preload::is_new(name) {
                let programs = [of.compute, of.mesh, of.vertex, of.pixel];
                self.stands.lock().unwrap_or_else(PoisonError::into_inner).ask(Asked { when: Instant::now(), name, whole, quad, programs });
            }
        }
    }

    /// Whether something stood still since the last look, for the log.
    fn look(&self) {
        let stood = slow::sums()[On::Stood as usize];
        let line = self.stands.lock().unwrap_or_else(PoisonError::into_inner).look(Instant::now(), stood, |of| self.tier(of));
        if let Some(line) = line {
            tracing::info!("PC renderer: {line}");
        }
    }

    /// What lists say of a pipeline, the likeliest first.
    fn tier(&self, of: &Asked) -> String {
        let all = self.before.len();
        if let Some(at) = self.before.get(&of.name) {
            format!("drawn with in earlier runs, number {} of {all} by how lately", at + 1)
        } else if let Some(at) = self.before.get(&of.whole) {
            format!("drawn with whole in earlier runs, number {} of {all} by how lately", at + 1)
        } else if let Some(at) = OFTEN.as_chunks::<16>().0.iter().position(|name| [of.name, of.whole].contains(&Name::from_le_bytes(*name))) {
            format!("others drew with it, number {} of {} by how often", at + 1, OFTEN.len() / 16)
        } else {
            "in no list".into()
        }
    }

    /// These were drawn with in the last minutes, the latest first: the next start makes them before others.
    pub(crate) fn lately(&self, names: &[Name]) {
        if super::frames::world_drawn() && super::preload::knows() {
            self.look();
        }
        if !names.is_empty() {
            self.append(Entry::Lately(names.into()));
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.known.read().unwrap_or_else(PoisonError::into_inner).len()
    }
}

impl Drop for Drawn {
    fn drop(&mut self) {
        drop(self.to_write.take());
        if let Some(writer) = self.writer.take() && writer.join().is_err() {
            tracing::warn!("PC renderer: drawn.bin writer panicked");
        }
    }
}

/// The description or list the bytes begin with, if it is whole, and what stands beside its length.
fn one(rest: &[u8]) -> Option<(&[u8], u32)> {
    let word = |at: usize| Some(u32::from_le_bytes(rest.get(at..at + 4)?.try_into().ok()?));
    let words = rest.get(BEFORE..BEFORE.checked_add(word(0)? as usize)?)?;
    let want = u64::from_le_bytes(rest[8..BEFORE].try_into().ok()?);
    (sum(words) == want).then_some((words, word(4)?))
}

/// What a pipeline's draws are like: a mesh program or not, a pixel program or not, and the formats they draw into. What fades in and out
/// (the engine does that by the quad mask) goes by this: the world's own passes, not shadows, light or the screen's.
fn kind(p: &Pipeline) -> Option<(bool, bool, Vec<i32>, i32)> {
    let g = p.graphics.as_ref()?;
    let targets = g.targets.RTFormats.iter().take(g.targets.NumRenderTargets as usize).map(|f| f.0).collect();
    Some((p.mesh.is_some(), p.pixel.is_some(), targets, g.depth_format.0))
}

/// The targets of the world's own passes over the depth of format [`WORLD_DEPTH`]: only into these did the engine ever draw with the quad mask (12-23:
/// 191 pipelines). So these fade also where nothing was drawn yet: a first start has no list to learn it from, and would leave them all to play.
const WORLD: [&[i32]; 3] = [&[29, 28, 28, 28, 34, 28], &[29, 28, 28, 28, 28, 28], &[29, 28, 34]];
const WORLD_DEPTH: i32 = 20;

/// Whether what a pipeline draws can fade in and out ([`WORLD`]).
pub(super) fn may_fade(p: &Pipeline) -> bool {
    kind(p).is_some_and(|k| of_the_world(&k))
}

type Kind<T> = (bool, bool, T, i32);

fn of_the_world<T: AsRef<[i32]>>((_, pixel, targets, depth): &Kind<T>) -> bool {
    *pixel && *depth == WORLD_DEPTH && WORLD.contains(&targets.as_ref())
}

#[derive(PartialEq, Eq, Hash)]
struct Targets([i32; 8], u8);

impl AsRef<[i32]> for Targets {
    fn as_ref(&self) -> &[i32] {
        &self.0[..usize::from(self.1)]
    }
}

fn fixed_kind(p: &Pipeline) -> Option<Kind<Targets>> {
    let g = p.graphics.as_ref()?;
    let mut targets = Targets([0; 8], g.targets.NumRenderTargets.min(8) as u8);
    for (to, f) in targets.0.iter_mut().zip(g.targets.RTFormats).take(usize::from(targets.1)) {
        *to = f.0;
    }
    Some((p.mesh.is_some(), p.pixel.is_some(), targets, g.depth_format.0))
}

pub(super) fn in_order_fast(all: Vec<Pipeline>, drawn: Vec<Wanted>, scan: StateScan) -> Vec<(u8, Wanted)> {
    order(all, drawn, scan, fixed_kind, |p| [p.compute, p.mesh, p.vertex, p.pixel].into_iter().flatten())
}

/// The pipelines of `all` and `drawn`, those that the game will most likely want first, each with a number for that: what was drawn with (0), what is
/// made of programs something was drawn with, what has one of them, the rest; then, with the quad mask, all of a kind that something was drawn with so,
/// and of the world's ([`WORLD`]).
pub(super) fn in_order(all: Vec<Pipeline>, drawn: Vec<Wanted>) -> Vec<(u8, Wanted)> {
    in_order_for(all, drawn, PRELOAD.get())
}

pub(super) fn in_order_for(all: Vec<Pipeline>, drawn: Vec<Wanted>, scan: StateScan) -> Vec<(u8, Wanted)> {
    order(all, drawn, scan, kind, |p| [p.compute, p.mesh, p.vertex, p.pixel].into_iter().flatten().collect::<Vec<u64>>().into_iter())
}

fn order<T: AsRef<[i32]> + Eq + std::hash::Hash, I: Iterator<Item = u64>>(
    all: Vec<Pipeline>, mut drawn: Vec<Wanted>, scan: StateScan, kind: fn(&Pipeline) -> Option<Kind<T>>, programs: fn(&Pipeline) -> I,
) -> Vec<(u8, Wanted)> {
    let seen: Set<u64> = drawn.iter().flat_map(|(p, _)| programs(p)).collect();
    let mut known = Set::with_capacity_and_hasher(drawn.len() + all.len(), Default::default());
    // Keep the first (most recent) representative before assigning scan slots.
    // The old path kept duplicate explicit requests for a later cache check.
    drawn.retain(|(p, quad)| known.insert(scan.name(p, *quad)) || scan == StateScan::Descriptions);
    let mut rest: Vec<(u8, Pipeline)> = all
        .into_iter()
        .filter(|p| known.insert(scan.name(p, false)))
        .map(|p| {
            let mut total = 0;
            let among = programs(&p).inspect(|_| total += 1).filter(|h| seen.contains(h)).count();
            (if among == total { 1 } else if among > 0 { 2 } else { 3 }, p)
        })
        .collect();
    rest.sort_by_key(|r| r.0);
    let fading: Set<_> = drawn.iter().filter(|(_, quad)| *quad).filter_map(|(p, _)| kind(p)).collect();
    let whole = drawn.iter().filter(|(_, quad)| !quad).map(|(p, _)| p).chain(rest.iter().map(|(_, p)| p));
    let fades = whole.filter(|p| kind(p).is_some_and(|k| of_the_world(&k) || fading.contains(&k)) && known.insert(scan.name(p, true)));
    let masked: Vec<_> = fades.map(|p| (4, (p.clone(), true))).collect();
    drawn.into_iter().map(|of| (0, of)).chain(rest.into_iter().map(|(when, p)| (when, (p, false)))).chain(masked).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use super::*;
    use crate::render::compiled::tests::folder;
    use crate::render::pipelines::{KEPT, Pipelines, STAYS};

    /// A compute pipeline's description, as the engine's are written down; and one of a vertex and a pixel program.
    fn compute(hash: u64) -> Vec<u8> {
        let mut words = vec![1, 5];
        words.extend(hash.to_le_bytes());
        words.push(0);
        words
    }
    fn pair(vertex: u64, pixel: u64) -> Vec<u8> {
        let mut words = vec![2, 0];
        words.extend(vertex.to_le_bytes());
        words.push(1);
        words.extend(pixel.to_le_bytes());
        words.push(1);
        words
    }
    fn of(words: &[u8]) -> Pipeline {
        created::pipeline(words).expect("a description")
    }
    fn hashes(all: &[Wanted]) -> Vec<(u64, u64, bool)> {
        all.iter().map(|(p, quad)| (p.compute.or(p.vertex).unwrap(), p.pixel.unwrap_or(0), *quad)).collect()
    }

    fn shadow(bias: i32, clamp: f32, slope: f32) -> Pipeline {
        let mut p = of(&pair(7, 8));
        let r = &mut p.graphics.as_mut().unwrap().rasterizer;
        (r.DepthBias, r.DepthBiasClamp, r.SlopeScaledDepthBias) = (bias, clamp, slope);
        p
    }

    #[test]
    fn state_scan_preserves_fixed_bias_and_all_other_state() {
        let a = shadow(2, 0.25, 1.0);
        let b = shadow(-10, 0.5, 3.0);
        let listed = StateScan::Listed;
        let key = listed.name(&a, false);
        assert_eq!(key, listed.name(&b, false));
        assert_ne!(key, listed.name(&b, true));
        let mut mask = b.clone();
        mask.graphics.as_mut().unwrap().sample_mask = 3;
        assert_ne!(key, listed.name(&mask, false));
        assert_eq!(listed.name(&a, true), listed.name(&mask, true));
        for p in [shadow(0, 0.0, 0.0), shadow(2, -0.0, 1.0), shadow(2, f32::NAN, 1.0),
                  shadow(2, 0.5, f32::INFINITY), shadow((1 << 24) + 1, 0.5, 1.0), mask] {
            assert_ne!(key, listed.name(&p, false));
        }
        for scan in [StateScan::Fixed, StateScan::Descriptions] {
            assert_ne!(scan.name(&a, false), scan.name(&b, false));
        }
        assert_ne!(name_of(&a, false), name_of(&b, false));
        assert_eq!(StateScan::Descriptions.name(&a, false), name_of(&a, false));
    }

    #[test]
    fn state_scan_keeps_the_first_request_and_distinct_forms_in_both_orders() {
        let a = shadow(2, 0.25, 1.0);
        let b = shadow(-10, 0.5, 3.0);
        let cs = Pipeline::compute(9, 1);
        let all = vec![a.clone(), b.clone(), Pipeline::compute(9, 0)];
        let drawn = vec![(b.clone(), false), (a, false), (cs.clone(), false), (cs, false), (b.clone(), true)];
        let names = |v: Vec<(u8, Wanted)>| v.iter().map(|(t, (p, q))| (*t, name_of(p, *q))).collect::<Vec<_>>();
        for (scan, total) in [(StateScan::Descriptions, 7), (StateScan::Fixed, 6), (StateScan::Listed, 4)] {
            let fast = names(in_order_fast(all.clone(), drawn.clone(), scan));
            assert_eq!(fast, names(in_order_for(all.clone(), drawn.clone(), scan)));
            assert_eq!(fast.len(), total);
            assert_eq!(fast[0], (0, name_of(&b, false)));
            assert!(fast.contains(&(0, name_of(&b, true))));
            assert!(fast.contains(&(1, name_of(&Pipeline::compute(9, 0), false))));
        }
    }

    #[test]
    fn state_scan_filters_before_priority_prefixes_and_preload_truncation() {
        let (a, b, c) = (shadow(1, 0.5, 1.0), shadow(2, 0.5, 1.0), shadow(3, 0.5, 1.0));
        let other = of(&pair(17, 18));
        let named = vec![(a, false)];
        let names: Vec<_> = [&b, &c, &other].into_iter().flat_map(|p| name_of(p, false).to_le_bytes()).collect();
        for (scan, expected) in [(StateScan::Listed, 1), (StateScan::Fixed, 3), (StateScan::Descriptions, 3)] {
            scan.begin_preload();
            let all = vec![b.clone(), c.clone(), other.clone()];
            let (priority, others) = often_split(&names, &all, &named);
            assert_eq!(priority.len() + others.len(), expected);
            let more = super::super::preload::likely(all, named.clone(), 1);
            assert_eq!(more.len(), 1);
            assert_eq!(more[0].0.vertex, if expected == 1 { other.vertex } else { b.vertex });
        }
    }

    /// Only reads the two lists. Time ordering separately from file I/O, cloning,
    /// cache probes and driver work. Compare against the full description order.
    #[test]
    #[ignore = "needs TEQUILA_TEST_PACK and TEQUILA_TEST_KEPT"]
    fn state_scan_of_the_engine_lists() {
        let list = super::super::pack::tests::real().with_extension("pipelines");
        let folder = std::path::PathBuf::from(std::env::var_os("TEQUILA_TEST_KEPT").unwrap());
        let all = created::pipelines(&list).unwrap();
        let drawn = met_in(&std::fs::read(folder.join(FILE)).unwrap());
        let mut named = drawn.clone();
        named.extend(often(OFTEN, &all, &drawn));
        let old = in_order_fast(all.clone(), named.clone(), StateScan::Descriptions);
        for (label, scan) in [("fixed", StateScan::Fixed), ("listed", StateScan::Listed)] {
            let mut first = scan.first_shadow();
            let count = drawn.iter().filter(|of| first(of)).count();
            let mut seen = Set::default();
            let names = |(tier, (p, q)): &(u8, Wanted)| (*tier, name_of(p, *q));
            let expected: Vec<_> = old.iter().filter(|(_, (p, q))| seen.insert(scan.name(p, *q))).map(names).collect();
            let new = in_order_fast(all.clone(), named.clone(), scan);
            assert_eq!(new.iter().map(names).collect::<Vec<_>>(), expected);
            println!("{label}: {} of {} drawn, {} of {} scan slots", count, drawn.len(), new.len(), old.len());
            let mut times = [Vec::new(), Vec::new()];
            for way in [0, 1, 1, 0, 1, 0, 0, 1] {
                let (all, named) = (all.clone(), named.clone());
                let start = Instant::now();
                let order = in_order_fast(all, named, [StateScan::Descriptions, scan][way]);
                times[way].push(start.elapsed().as_micros());
                assert_eq!(order.len(), [old.len(), new.len()][way]);
            }
            println!("{label} ordering in us, descriptions then states: {times:?}");
        }
    }

    /// What this process has in ordinary memory and on the card, in MiB.
    fn memory(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) -> (f64, f64) {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIFactory4};
        use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
        use windows::Win32::System::Threading::GetCurrentProcess;
        // SAFETY: plain queries.
        unsafe {
            let mut of = PROCESS_MEMORY_COUNTERS_EX::default();
            let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut of).cast::<PROCESS_MEMORY_COUNTERS>(), size).expect("this process' memory");
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("DXGI");
            let adapter: IDXGIAdapter3 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).expect("the card");
            let mut card = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut card).expect("the card's memory");
            (of.PrivateUsage as f64 / f64::from(1 << 20), card.CurrentUsage as f64 / f64::from(1 << 20))
        }
    }

    /// The pipelines, and what a run drew with. `TEQUILA_TEST_KEPT`: the folder of a run's kept pipelines. Only the list of what it drew with is read
    /// there. The compiled ones are the tests' own, in a folder that stays: a process with another build of Direct3D than the game's would empty the
    /// game's ([`super::super::compiled`]). The first run compiles them, the next has them from disk.
    fn of_a_run(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) -> (Pipelines, Vec<Wanted>) {
        let of_run = std::path::PathBuf::from(std::env::var("TEQUILA_TEST_KEPT").unwrap_or_else(|_| r"WORK\Larp\cache-h5g\pipelines\pc".into()));
        let folder = std::env::temp_dir().join("tequila-kept-alive");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::copy(of_run.join(FILE), folder.join(FILE)).expect("the list of a run");
        let head = crate::render::compiled::card(device).unwrap();
        let compiled = crate::render::compiled::Compiled::open(&folder, head).unwrap();
        let (_, drawn) = Drawn::open(&folder).unwrap();
        let pack = std::sync::Arc::new(crate::render::pack::Pack::open(&crate::render::pack::tests::real()).unwrap());
        (Pipelines::with(device, pack, 8, Some(compiled)).unwrap(), drawn)
    }

    /// `TEQUILA_TEST_MOST`: so many pipelines, 500 after the other; `TEQUILA_TEST_ALIVE`: so many states stay. (See [`of_a_run`].)
    #[test]
    #[ignore = "needs the pack and the list a run of the game kept"]
    fn what_a_pipeline_costs_that_is_kept_alive() {
        let number = |name: &str, or: usize| std::env::var(name).map_or(or, |v| v.parse().expect("a number"));
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        let (pipelines, drawn) = of_a_run(&gpu.device);
        let pipelines = pipelines.at_most(number("TEQUILA_TEST_ALIVE", KEPT));
        let before = memory(&gpu.device);
        println!("{} drawn with, {} may stay; before: {:.0} MiB of ordinary memory, {:.0} on the card", drawn.len(), pipelines.most(), before.0, before.1);
        let mut count = 0;
        for some in drawn[..drawn.len().min(number("TEQUILA_TEST_MOST", 500))].chunks(500) {
            let began = Instant::now();
            let made: Vec<_> = some.iter().map(|(p, quad)| pipelines.get(p, *quad)).collect();
            made.iter().for_each(|m| {
                m.wait(Duration::from_secs(60));
            });
            let took = began.elapsed().as_secs_f64() * 1000.0;
            gpu.run(|list| {
                made.iter().for_each(|m| {
                    pipelines.want(m);
                    m.set(list);
                });
            });
            // (A minute without them.)
            // SAFETY: the list that had them is through.
            (0..=STAYS).for_each(|_| _ = unsafe { pipelines.turn(&|_| true) });
            count += some.len();
            let (now, s) = (memory(&gpu.device), pipelines.stats());
            let there = s.made - s.gone;
            println!(
                "{count:5} made, the last in {took:6.0} ms; {there:5} there: {:.0} MiB of ordinary memory, {:.3} for each; {:.0} on the card",
                now.0 - before.0,
                (now.0 - before.0) / there as f64,
                now.1 - before.1
            );
        }
        let s = pipelines.stats();
        println!("{} made, {} of them from disk, {} failed; {}", s.made, s.from_disk, s.failed, pipelines.kept());
        drop(pipelines);
        let after = memory(&gpu.device);
        println!("gone: {:.0} MiB of ordinary memory, {:.0} on the card", after.0 - before.0, after.1 - before.1);
    }

    /// What the first set of a state costs whoever records a draw, and whether it is less when somebody has set it before in a list that is never sent.
    /// `TEQUILA_TEST_MOST`: of so many pipelines. (See [`of_a_run`]: the second run says it, with all of them from disk.)
    #[test]
    #[ignore = "needs the pack and the list a run of the game kept"]
    fn what_the_first_set_of_a_state_costs() {
        use windows::Win32::Graphics::Direct3D12::*;
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        let (pipelines, drawn) = of_a_run(&gpu.device);
        let most = std::env::var("TEQUILA_TEST_MOST").map_or(900, |v| v.parse().expect("a number"));
        let pipelines = pipelines.at_most(4 * KEPT);
        let made: Vec<_> = drawn.iter().take(most).map(|(p, quad)| pipelines.get(p, *quad)).collect();
        made.iter().for_each(|m| _ = m.wait(Duration::from_secs(120)));
        let made: Vec<_> = made.into_iter().filter(|m| m.state().is_some()).collect();
        let set = |state: &ID3D12PipelineState, list: &ID3D12GraphicsCommandList| {
            let began = Instant::now();
            // SAFETY: a list that is being recorded, and a state that lives.
            unsafe { list.SetPipelineState(state) };
            began.elapsed().as_secs_f64() * 1000.0
        };
        let line = |what: &str, mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            let at = |p: f64| all[(p * (all.len() - 1) as f64) as usize];
            println!("{what}: {} sets, {:.2} ms in all, median {:.4}, p99 {:.3}, longest {:.2}, {} of 0.5 ms or more", all.len(), all.iter().sum::<f64>(), at(0.5), at(0.99), at(1.0), all.iter().filter(|&&t| t >= 0.5).count());
        };
        // SAFETY: lists of our own; the first is never sent, the second ends before its allocator goes.
        unsafe {
            let list = || {
                let of: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
                let list: ID3D12GraphicsCommandList = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &of, None).expect("a list");
                (of, list)
            };
            let state = |i: usize| made[i].state().expect("it is made");
            // Every other one is set by the side first.
            let before = memory(&gpu.device).0;
            let aside = list();
            line("aside", (1..made.len()).step_by(2).map(|i| set(state(i), &aside.1)).collect());
            let with_list = memory(&gpu.device).0;
            aside.1.Close().expect("the list closes");
            drop(aside);
            let after = memory(&gpu.device).0;
            println!("memory: {:.2} MiB more for {} states, {:.2} once the list is gone", with_list - before, made.len() / 2, after - before);
            // Whether that counts for a list of compute, too.
            let of: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE).expect("an allocator");
            let compute: ID3D12GraphicsCommandList = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &of, None).expect("a list");
            let of_compute = |odd: usize| (0..made.len()).filter(|i| i % 2 == odd && made[*i].is_compute()).collect::<Vec<_>>();
            let some = of_compute(1);
            if !some.is_empty() {
                line("set aside before, in a list of compute", some.into_iter().map(|i| set(state(i), &compute)).collect());
            }
            compute.Close().expect("the list closes");
            let draws = list();
            let (first, second): (Vec<_>, Vec<_>) = (0..made.len()).map(|i| (i, set(state(i), &draws.1))).partition(|(i, _)| i % 2 == 0);
            line("first set of all", first.into_iter().map(|t| t.1).collect());
            line("set aside before", second.into_iter().map(|t| t.1).collect());
            line("once more", (0..made.len()).map(|i| set(state(i), &draws.1)).collect());
            draws.1.Close().expect("the list closes");
        }
        println!("{}", pipelines.kept());
    }

    /// Whether a set waits for what another thread does with the driver: sets others for the first time, or makes pipelines (a run that has them on disk,
    /// and one that compiles them). `TEQUILA_TEST_MOST`: so many are made beside it, twice. The first 900 of the list are there already.
    #[test]
    #[ignore = "needs the pack and the list a run of the game kept"]
    fn what_holds_up_a_set_on_another_thread() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        use windows::Win32::Graphics::Direct3D12::*;
        const EACH: usize = 100;
        const AT_ONCE: usize = 300;
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        let (pipelines, drawn) = of_a_run(&gpu.device);
        let beside = std::env::var("TEQUILA_TEST_MOST").map_or(150, |v| v.parse().expect("a number"));
        let pipelines = pipelines.at_most(4 * KEPT);
        let made: Vec<_> = drawn.iter().take(900).map(|(p, quad)| pipelines.get(p, *quad)).collect();
        made.iter().for_each(|m| _ = m.wait(Duration::from_secs(120)));
        let states: Vec<ID3D12PipelineState> = made.iter().filter_map(|m| m.state().cloned()).collect();
        let list = || {
            // SAFETY: plain creations.
            unsafe {
                let of: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).expect("an allocator");
                let list: ID3D12GraphicsCommandList = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &of, None).expect("a list");
                (list, of)
            }
        };
        let (warm, fresh) = states.split_at(10);
        let (at_once, mut fresh) = fresh.split_at(AT_ONCE);
        let line = |what: &str, mut all: Vec<f64>| {
            all.sort_by(f64::total_cmp);
            let at = |p: f64| all[(p * (all.len() - 1) as f64) as usize];
            println!("  {what}: {} sets, median {:.4}, p99 {:.3}, longest {:.2}, {} of 0.5 ms or more", all.len(), at(0.5), at(0.99), at(1.0), all.iter().filter(|&&t| t >= 0.5).count());
        };
        // Records as the game does, a little at a time.
        let mut records = |what: &str| {
            let (now, rest) = fresh.split_at(EACH);
            fresh = rest;
            let (list, _of) = list();
            // SAFETY: a list that is recorded and never sent, and states that live.
            let set = |state: &ID3D12PipelineState| unsafe {
                let began = Instant::now();
                list.SetPipelineState(state);
                began.elapsed().as_secs_f64() * 1000.0
            };
            warm.iter().for_each(|s| _ = set(s));
            let (began, (mut first, mut again)) = (Instant::now(), (Vec::new(), Vec::new()));
            for state in now {
                first.push(set(state));
                again.extend(warm.iter().map(set));
                let step = Instant::now();
                while step.elapsed() < Duration::from_micros(500) {
                    std::hint::spin_loop();
                }
            }
            println!("{what}: {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
            line("first sets", first);
            line("sets of what was set before", again);
        };
        // All processors have something to do, at the rank of the game's own threads.
        let with_all_busy = |what: &mut dyn FnMut()| {
            let over = AtomicBool::new(false);
            std::thread::scope(|s| {
                (0..std::thread::available_parallelism().map_or(8, |n| n.get())).for_each(|_| {
                    s.spawn(|| while !over.load(Relaxed) { std::hint::spin_loop() });
                });
                what();
                over.store(true, Relaxed);
            });
        };
        records("alone");
        with_all_busy(&mut || records("alone, all processors busy"));
        std::thread::scope(|s| {
            let sets = s.spawn(|| {
                let (list, _of) = list();
                let began = Instant::now();
                // SAFETY: as above.
                at_once.iter().for_each(|state| unsafe { list.SetPipelineState(state) });
                began.elapsed().as_secs_f64() * 1000.0
            });
            records("beside a thread that sets others for the first time");
            println!("  (that one was through after {:.0} ms)", sets.join().unwrap());
        });
        let mut others = drawn[drawn.len().min(900)..].chunks(beside);
        let mut beside_making = |what: &str, records: &mut dyn FnMut(&str)| {
            let before = pipelines.stats();
            let some: Vec<_> = others.next().unwrap_or_default().iter().map(|(p, quad)| pipelines.prepare(p, *quad)).collect();
            records(what);
            let after = pipelines.stats();
            println!("  ({} made meanwhile, {} of them from disk, {} still to do)", after.made - before.made, after.from_disk - before.from_disk, after.waiting);
            some.iter().for_each(|m| _ = m.wait(Duration::from_secs(120)));
        };
        beside_making("beside six threads that make others", &mut records);
        beside_making("beside six threads that make others, all processors busy", &mut |what| with_all_busy(&mut || records(what)));
        println!("{}", pipelines.kept());
    }

    /// How well [`in_order`] knows beforehand what a run will draw with: of all that was ever met (`TEQUILA_TEST_KEPT`: the folder of a run) it is told
    /// the first `TEQUILA_TEST_MET`, and has to have the others early.
    #[test]
    #[ignore = "needs the lists a run of the game kept"]
    fn what_is_drawn_with_next_stands_early_in_the_order() {
        let folder = std::path::PathBuf::from(std::env::var("TEQUILA_TEST_KEPT").unwrap_or_else(|_| r"WORK\Larp\cache-h5g\pipelines\pc".into()));
        let file = std::fs::read(folder.join(FILE)).expect("the list of a run");
        let met: Vec<Wanted> = Said::of(&file).met.into_iter().map(|(of, _)| of).collect();
        let mut all = Vec::new();
        for list in [crate::render::pack::tests::real().with_extension("pipelines"), folder.join("created.bin"), folder.join("../created-pipelines.bin")] {
            all.extend(created::pipelines(&list).unwrap_or_default());
        }
        let known = std::env::var("TEQUILA_TEST_MET").map_or(met.len() * 9 / 10, |n| n.parse().expect("a number")).min(met.len());
        let order = in_order(all, met[..known].to_vec());
        let mut kinds = [0usize; 5];
        order.iter().for_each(|(kind, _)| kinds[usize::from(*kind)] += 1);
        let at: HashMap<Name, (usize, u8)> = order.iter().enumerate().map(|(n, (kind, (p, quad)))| (name_of(p, *quad), (n, *kind))).collect();
        let (mut found, mut of_kind, mut nowhere) = (Vec::new(), [0usize; 5], 0);
        for (p, quad) in &met[known..] {
            match at.get(&name_of(p, *quad)) {
                Some(&(n, kind)) => {
                    found.push(n);
                    of_kind[usize::from(kind)] += 1;
                }
                None => nowhere += 1,
            }
        }
        found.sort_unstable();
        println!("{known} known of {}; the order has {}: {kinds:?} by kind", met.len(), order.len());
        println!("{} came later: {of_kind:?} by kind, {nowhere} not in it", met.len() - known);
        for most in [8_000, 12_000, 16_000, 24_000, 32_000, 48_000, 64_000, 100_000] {
            println!("  among the first {most:6}: {}", found.partition_point(|&n| n < most));
        }
    }

    /// What [`super::super::preload`] costs: `TEQUILA_TEST_MOST` states, what lists name first. (See [`of_a_run`]: the second run says it.)
    #[test]
    #[ignore = "needs the pack and the list a run of the game kept"]
    fn what_a_fuller_start_costs() {
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        let (pipelines, drawn) = of_a_run(&gpu.device);
        let most = std::env::var("TEQUILA_TEST_MOST").map_or(4 * KEPT, |v| v.parse().expect("a number"));
        let pipelines = pipelines.at_most(most);
        let all = created::pipelines(&crate::render::pack::tests::real().with_extension("pipelines")).unwrap();
        let mut named = drawn;
        named.extend(often(OFTEN, &all, &named));
        let began = Instant::now();
        let more = crate::render::preload::likely(all, named.clone(), most.saturating_sub(named.len()));
        println!("{} by name, {} more ({} of compute), put in order in {:.0} ms", named.len(), more.len(), more.iter().filter(|(p, _)| p.compute.is_some()).count(), began.elapsed().as_secs_f64() * 1000.0);
        let before = memory(&gpu.device).0;
        for (what, some) in [("by name", &named), ("more", &more)] {
            let began = Instant::now();
            let made: Vec<_> = some.iter().map(|(p, quad)| pipelines.prepare(p, *quad)).collect();
            made.iter().for_each(|m| _ = m.wait(Duration::from_secs(600)));
            let s = pipelines.stats();
            println!("{what}: {:.1} s; {} made, {} from disk, {} failed: {:.0} MiB of ordinary memory", began.elapsed().as_secs_f64(), s.made, s.from_disk, s.failed, memory(&gpu.device).0 - before);
        }
        println!("{}", pipelines.kept());
    }

    /// What another player's or day's run (`TEQUILA_TEST_NEXT`: its folder) drew with that a start with the lists of `TEQUILA_TEST_KEPT` and [`OFTEN`]
    /// does not make ahead by those alone, and how early in [`in_order`] it stands: how much more a start has to make to have it.
    #[test]
    #[ignore = "needs the lists two runs of the game kept"]
    fn what_a_fuller_start_would_have_had() {
        let folder = |name: &str| std::path::PathBuf::from(std::env::var(name).expect("the folder of a run"));
        let met = |of: &std::path::Path| met_in(&std::fs::read(of.join(FILE)).expect("the list of a run"));
        let (own, next) = (folder("TEQUILA_TEST_KEPT"), folder("TEQUILA_TEST_NEXT"));
        let mut all = created::pipelines(&crate::render::pack::tests::real().with_extension("pipelines")).unwrap();
        all.extend(created::pipelines(&own.join("created.bin")).unwrap_or_default());
        let mut drawn = if std::env::var("TEQUILA_TEST_NEW").is_ok() { Vec::new() } else { met(&own) };
        drawn.extend(often(OFTEN, &all, &drawn));
        let known = drawn.len();
        let order = in_order(all, drawn);
        let mut kinds = [0usize; 5];
        order.iter().for_each(|(kind, _)| kinds[usize::from(*kind)] += 1);
        let at: HashMap<Name, usize> = order.iter().enumerate().map(|(n, (_, (p, quad)))| (name_of(p, *quad), n)).collect();
        let next = met(&next);
        let mut found: Vec<usize> = next.iter().filter_map(|(p, quad)| at.get(&name_of(p, *quad)).copied()).collect();
        found.sort_unstable();
        println!("{known} are made ahead by name, {kinds:?} by kind; the other run drew with {}, {} of them in no list", next.len(), next.len() - found.len());
        println!("  had by name: {}", found.partition_point(|&n| n < known));
        let mut dense: HashMap<String, (usize, usize)> = HashMap::new();
        let hits: HashSet<usize> = found.iter().copied().collect();
        for (i, (tier, (p, quad))) in order.iter().enumerate().skip(known) {
            let k = kind(p).map_or("compute".into(), |k| format!("{k:?}"));
            let of = dense.entry(format!("{tier} {k} {quad}")).or_default();
            *of = (of.0 + usize::from(hits.contains(&i)), of.1 + 1);
        }
        let mut dense: Vec<_> = dense.into_iter().filter(|(_, n)| n.0 > 0).collect();
        dense.sort_by_key(|(_, (hit, all))| std::cmp::Reverse(hit * 1_000_000 / all));
        dense.iter().take(45).for_each(|(k, (hit, all))| println!("    {hit:4} of {all:6}: {k}"));
        for most in [8_000, 12_000, 16_000, 24_000, 32_000, 48_000, 64_000, 96_000, 200_000] {
            println!("  had among the first {most:6}: {}", found.partition_point(|&n| n < most));
        }
    }

    /// The kinds of pipelines ([`kind`]) in the game's list, and how many of each were drawn with, whole and with the quad mask (`TEQUILA_TEST_KEPT`).
    #[test]
    #[ignore = "needs the lists a run of the game kept"]
    fn what_fades_by_kind() {
        let folder = std::path::PathBuf::from(std::env::var("TEQUILA_TEST_KEPT").expect("the folder of a run"));
        let file = std::fs::read(folder.join(FILE)).expect("the list of a run");
        let real = crate::render::pack::tests::real();
        let pack = crate::render::pack::Pack::open(&real).unwrap();
        let mut kinds = HashMap::<_, [usize; 5]>::new();
        for p in created::pipelines(&real.with_extension("pipelines")).unwrap() {
            let Some(k) = kind(&p) else { continue };
            let n = kinds.entry(k).or_default();
            n[0] += 1;
            n[1] += usize::from(p.pixel.is_none_or(|h| pack.has(h, crate::render::desc::Stage::Quad)));
            n[2] += usize::from(p.graphics.as_ref().is_some_and(|g| g.samples.Count == 4));
        }
        for ((p, quad), _) in Said::of(&file).met {
            if let Some(k) = kind(&p) {
                kinds.entry(k).or_default()[3 + usize::from(quad)] += 1;
            }
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|(_, n)| std::cmp::Reverse((n[4], n[0])));
        println!("(mesh, pixel, targets, depth): listed, with a program for the mask, of four samples, drawn whole, drawn with the mask");
        kinds.iter().for_each(|(k, n)| println!("{k:?}: {n:?}"));
    }

    #[test]
    fn driving_and_met_states_precede_speculation_without_displacing_local_draws() {
        let met = &created::met()[0];
        let generic = Pipeline::compute(1, 0);
        let compute = Pipeline::compute(0x310a75ecf7e2c0e6, 0);
        let mesh = Pipeline {
            compute: None, mesh: Some(0x7cee7c6ff5849172), pixel: Some(0x498ee7c94137af1e),
            graphics: Some(created::plain()), ..Pipeline::compute(0, 0)
        };
        let other = Pipeline { pixel: Some(1), ..mesh.clone() };
        let names = name_of(&generic, false).to_le_bytes();
        let all = [&generic, met, &other, &compute, &mesh, met, &compute];
        let keys = |pace, own: &[Wanted]| frequent(&names, all, own, pace).iter().map(|(p, q)| name_of(p, *q)).collect::<Vec<_>>();
        assert_eq!(keys(true, &[]), [&compute, &mesh, met, &generic].map(|p| name_of(p, false)));
        assert_eq!(keys(true, &[(compute.clone(), false), (met.clone(), false)]), [&mesh, &generic].map(|p| name_of(p, false)));
        assert_eq!(keys(false, &[]), [name_of(&generic, false)]);
        assert!(frequent(&[], [&other], &[], true).is_empty(), "no missing met descriptions or partial pairs");
    }

    #[test]
    fn rc3_draw_waits_prioritize_only_the_missing_whole_states() {
        let driving = Pipeline {
            compute: None, mesh: Some(0x00fbb3129528954a), pixel: Some(0xb1562aaf361bf3d5),
            graphics: Some(created::plain()), ..Pipeline::compute(0, 0)
        };
        let interior = Pipeline { mesh: Some(0x564f01913edd3343), pixel: Some(0x2f713af317cbcab7), ..driving.clone() };
        let other = Pipeline { pixel: interior.pixel, ..driving.clone() };
        let mut variant = driving.clone();
        variant.graphics.as_mut().unwrap().sample_mask = 7;
        let all = [&other, &driving, &interior, &variant, &driving];
        let own = [(driving.clone(), false), (interior.clone(), true)];
        let names = name_of(&interior, false).to_le_bytes();
        let keys = |pace, guard| {
            let (priority, others) = frequent_split(&names, all, &own, pace, guard);
            [priority, others].map(|list| list.iter().map(|(p, q)| name_of(p, *q)).collect::<Vec<_>>())
        };
        let whole = name_of(&interior, false);
        assert_eq!(keys(true, true), [vec![whole, name_of(&variant, false)], vec![]]);
        assert_eq!(keys(true, false), [vec![], vec![whole]]);
        assert_eq!(keys(false, true), keys(true, false));
    }

    #[test]
    #[ignore = "needs the engine catalog (TEQUILA_TEST_LIST)"]
    fn rc3_draw_waits_in_the_engine_catalog() {
        let all = created::pipelines(&created::real()).unwrap();
        let pairs = [(0x00fbb3129528954a, 0xb1562aaf361bf3d5), (0x564f01913edd3343, 0x2f713af317cbcab7)];
        let mut states = HashSet::new();
        for pair in pairs {
            let found: HashSet<_> = all.iter().filter(|p| p.mesh.zip(p.pixel) == Some(pair)).map(|p| name_of(p, false)).collect();
            assert!(!found.is_empty(), "{pair:x?}");
            states.extend(found);
        }
        let (priority, others) = often_split(OFTEN, all.iter().chain(created::met()), &[]);
        let keys = |list: &[Wanted]| list.iter().map(|(p, q)| name_of(p, *q)).collect::<HashSet<_>>();
        let early = keys(&priority);
        let late = keys(&others);
        let guard = super::super::preload::paced() && super::super::dlss_inputs::says("LARP_PC_STUTTER_GUARD");
        println!("guard={guard}: {} catalog entries, {} priority, {} of {} reported states in priority, {} in general list",
            all.len(), early.len(), states.intersection(&early).count(), states.len(), states.intersection(&late).count());
        assert_eq!(states.intersection(&early).count(), if guard { states.len() } else { 0 });
        assert!(states.is_disjoint(&late));
        assert_eq!(early.len(), priority.len());
    }

    #[test]
    #[ignore = "needs the engine catalog (TEQUILA_TEST_LIST)"]
    fn reported_driving_stalls_fit_even_the_shorter_frequent_list() {
        let all = created::pipelines(&created::real()).unwrap();
        let wanted = frequent(OFTEN, all.iter().chain(created::met()), &[], true);
        let first: HashSet<_> = wanted.iter().take(688).map(|(p, q)| name_of(p, *q)).collect();
        let reported: HashSet<_> = all.iter().filter(|p| driving(p, true)).map(|p| name_of(p, false)).collect();
        let late: HashSet<_> = created::met().iter().map(|p| name_of(p, false)).collect();
        println!("{} driving states, {} late-created states", reported.len(), late.len());
        assert!(reported.len() >= 18 && reported.is_subset(&first) && late.is_subset(&first));
        assert_eq!(wanted.iter().map(|(p, q)| name_of(p, *q)).collect::<HashSet<_>>().len(), wanted.len());
    }

    #[test]
    fn what_others_drew_with_is_found_by_its_name() {
        let all = [compute(7), pair(1, 2), pair(3, 4)].map(|w| of(&w));
        let named = [(&all[2], true), (&all[0], false), (&all[1], false), (&of(&pair(8, 9)), false)];
        let names: Vec<u8> = named.iter().flat_map(|(p, quad)| name_of(p, *quad).to_le_bytes()).collect();
        assert_eq!(hashes(&often(&names, &all, &[])), [(3, 4, true), (7, 0, false), (1, 2, false)]);
        // (What this PC has drawn with itself is known already, in that form.)
        assert_eq!(hashes(&often(&names, &all, &[(all[0].clone(), false), (all[2].clone(), false)])), [(3, 4, true), (1, 2, false)]);
        let own: HashSet<_> = OFTEN.as_chunks::<16>().0.iter().collect();
        assert!(OFTEN.len().is_multiple_of(16) && own.len() == OFTEN.len() / 16 && own.len() > 3000);
    }

    /// What the classic version calls a pipeline in its lists (`crates/larp-gpu/src/pipeline/make.rs`, `key_of`; `host.rs`, `describe`).
    /// (Its list has the programs in the engine's order, which is one of two.)
    fn classic(p: &Pipeline, pixel_first: bool) -> String {
        use windows::Win32::Graphics::Direct3D12::*;
        let mut sum = blake3::Hasher::new();
        let mut programs = [("compute", p.compute), ("vertex", p.vertex), ("mesh", p.mesh), ("pixel", p.pixel)];
        if pixel_first {
            programs.reverse();
        }
        for (stage, hash) in programs {
            hash.iter().for_each(|h| _ = sum.update(stage.as_bytes()).update(format!("{h:016x}").as_bytes()));
        }
        if let Some(g) = &p.graphics {
            let d = &g.depth;
            let depth = D3D12_DEPTH_STENCIL_DESC {
                DepthEnable: d.DepthEnable,
                DepthWriteMask: d.DepthWriteMask,
                DepthFunc: d.DepthFunc,
                StencilEnable: d.StencilEnable,
                StencilReadMask: d.StencilReadMask,
                StencilWriteMask: d.StencilWriteMask,
                FrontFace: d.FrontFace,
                BackFace: d.BackFace,
            };
            let bias = g.rasterizer.DepthBias;
            let rasterizer = D3D12_RASTERIZER_DESC { DepthBias: if g.depth_format.0 == 118 { bias.saturating_mul(256) } else { bias }, ..g.rasterizer };
            let bounds = if d.DepthBoundsTestEnable.as_bool() { " depth-bounds" } else { "" };
            let input = |i: &crate::render::desc::Input| {
                let name = std::ffi::CStr::from_bytes_until_nul(&i.name).unwrap();
                format!("{name:?} {} {} {} {} {} {}", i.index, i.format.0, i.slot, i.offset, i32::from(i.per_instance), i.step)
            };
            let inputs: Vec<String> = g.inputs.iter().map(input).collect();
            let text = format!(
                "{:?} {} {rasterizer:?} {depth:?}{bounds} {inputs:?} {} {} {:?} {} {:?}",
                g.blend, g.sample_mask, g.strip_cut.0, g.topology, g.targets, g.depth_format.0, g.samples
            );
            sum.update(text.as_bytes());
        }
        sum.finalize().to_hex()[..32].to_owned()
    }

    /// `TEQUILA_TEST_CLASSIC`: a folder of the classic version's lists (`created-pipelines.bin`, `drawn-pipelines.txt`, `drawn-runs.txt`), `TEQUILA_TEST_KEPT`:
    /// one of this renderer's (`drawn.bin`); several of either with `;` between. What they and the list so far have goes into the list.
    #[test]
    #[ignore = "writes a file of the source, from the lists runs of the game kept"]
    fn what_was_drawn_with_is_written_down_for_others() {
        let folders = |name: &str| std::env::var(name).unwrap_or_default().split(';').filter(|f| !f.is_empty()).map(std::path::PathBuf::from).collect::<Vec<_>>();
        let mut times = HashMap::<Name, (usize, usize)>::new();
        for folder in folders("TEQUILA_TEST_CLASSIC") {
            let read = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap_or_default();
            // (In how many runs each was drawn with; the older list says only that it was.)
            let mut drawn = HashMap::<String, usize>::new();
            read("drawn-pipelines.txt").lines().for_each(|l| _ = drawn.entry(l.trim().to_owned()).or_default());
            read("drawn-runs.txt").lines().filter_map(|l| l.split_once(' ')).for_each(|(key, _)| *drawn.entry(key.to_owned()).or_default() += 1);
            let (all, mut found) = (drawn.len(), 0);
            for p in created::pipelines(&folder.join("created-pipelines.bin")).expect("the classic version's list") {
                let whole = [false, true].map(|first| classic(&p, first));
                let masked = whole.each_ref().map(|key| blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned());
                for (key, quad) in whole.map(|key| (key, false)).into_iter().chain(masked.map(|key| (key, true))) {
                    if let Some(runs) = drawn.remove(&key) {
                        found += 1;
                        times.entry(name_of(&p, quad)).or_default().0 += runs + 1;
                    }
                }
            }
            println!("{found} of {all} that {} names are found", folder.display());
        }
        for folder in folders("TEQUILA_TEST_KEPT") {
            let have = std::fs::read(folder.join(FILE)).expect("the list of a run");
            let said = Said::of(&have);
            println!("{} in {}", said.met.len(), folder.display());
            said.met.iter().for_each(|((p, quad), _)| times.entry(name_of(p, *quad)).or_default().0 += 1);
        }
        for (i, name) in OFTEN.as_chunks::<16>().0.iter().enumerate() {
            times.entry(Name::from_le_bytes(*name)).or_default().1 = OFTEN.len() - i;
        }
        let mut names: Vec<_> = times.into_iter().collect();
        names.sort_unstable_by_key(|(name, (runs, before))| (std::cmp::Reverse((*runs, *before)), *name));
        let bytes: Vec<u8> = names.iter().flat_map(|(n, _)| n.to_le_bytes()).collect();
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/often.bin"), bytes).unwrap();
        println!("{} names", names.len());
    }

    /// How much of the preparation the compute programs are, and what the list of what is often drawn with finds.
    #[test]
    #[ignore = "needs the pack and its list"]
    fn what_comes_first_before_play() {
        let gpu = crate::render::testgpu::Gpu::get().expect("a card");
        let real = crate::render::pack::tests::real();
        let pack = std::sync::Arc::new(crate::render::pack::Pack::open(&real).unwrap());
        let pipelines = Pipelines::new(&gpu.device, pack.clone(), 0).unwrap();
        let all = created::pipelines(&real.with_extension("pipelines")).unwrap();
        let found = often(OFTEN, &all, &[]);
        let quads = found.iter().filter(|(_, quad)| *quad).count();
        println!("{} of the {} often drawn with are found, {quads} of them with the mask, {} of compute", found.len(), OFTEN.len() / 16, found.iter().filter(|(p, _)| p.compute.is_some()).count());
        let work = |all: &mut dyn Iterator<Item = &Pipeline>| all.fold((0, 0u64), |(n, ms), p| (n + 1, ms + u64::from(pipelines.work(p))));
        println!("compute programs of the pack: {:?} (how many, ms of a thread)", work(&mut crate::render::prepare::alone(&pack).iter()));
        println!("of the engine's list: {:?}; often: {:?}", work(&mut all.iter().filter(|p| p.compute.is_some())), work(&mut found.iter().map(|(p, _)| p).filter(|p| p.compute.is_some())));
        let mut kinds: HashMap<_, usize> = HashMap::new();
        found.iter().filter(|(p, quad)| *quad && !may_fade(p)).for_each(|(p, _)| *kinds.entry(kind(p)).or_default() += 1);
        println!("fades, but is not known as the world's: {kinds:?}");
        for (what, first) in [("alone", Vec::new()), ("with those often drawn with", found.clone())] {
            let order = in_order(all.clone(), first);
            println!("a first start prepares, {what}: {} forms, {} with the mask", order.len(), order.iter().filter(|(_, (_, quad))| *quad).count());
        }
        let mut seen = HashSet::new();
        println!("all pairs of programs: {:?}", work(&mut all.iter().filter(|p| seen.insert([p.compute, p.mesh, p.vertex, p.pixel]))));
    }

    /// (`start.rs` makes all of the pack's ahead, and leaves out by name what this PC drew with.)
    #[test]
    fn a_compute_program_of_the_pack_has_the_name_of_the_engines() {
        assert_eq!(name_of(&Pipeline::compute(7, 0), false), name_of(&of(&compute(7)), false));
        assert_ne!(name_of(&Pipeline::compute(8, 0), false), name_of(&of(&compute(7)), false));
        let all = [7, 8, 9].map(|hash| Pipeline::compute(hash, 0)).to_vec();
        assert_eq!(hashes(&rest_of_compute(all, &[(of(&compute(8)), false)])), [(7, 0, false), (9, 0, false)]);
    }

    #[test]
    fn a_full_drawn_queue_drops_only_hints_and_leaves_new_names_retryable() {
        let (to_write, waiting) = sync_channel(1);
        let drawn = Drawn {
            known: RwLock::default(), to_write: Some(to_write), writer: None, asynchronous: true, skipped: Arc::default(),
            before: Map::default(), stands: Mutex::default(),
        };
        let note = |hash| drawn.note(&of(&compute(hash)), false, &compute(hash));
        note(1);
        note(1);
        note(2);
        drawn.lately(&[1]);
        assert_eq!((drawn.len(), drawn.skipped.load(Relaxed)), (1, 2));
        assert_eq!(waiting.try_recv().unwrap().entry.bytes(), record(&compute(1), 0));
        note(2);
        assert_eq!(waiting.try_recv().unwrap().entry.bytes(), record(&compute(2), 0));
        drop(waiting);
        note(3);
        assert_eq!(drawn.len(), 2);
    }

    /// A first drive in the world, after a run that only saw the menu: all it met is there at the next start, before what others drew with.
    #[test]
    fn what_a_first_drive_met_is_made_ahead_at_the_next_start() {
        let at = folder("drawn-first-drive");
        let _ = std::fs::remove_dir_all(&at);
        let drive = |hashes: std::ops::Range<u64>| {
            let (mut drawn, before) = Drawn::open(&at).unwrap();
            // (Each is on its way to the file before the next: how full the queue may be is another test's.)
            drawn.asynchronous = false;
            hashes.for_each(|hash| _ = drawn.note(&of(&compute(hash)), false, &compute(hash)));
            before
        };
        assert!(drive(1..20).is_empty());
        assert_eq!(drive(20..4252).len(), 19);
        let before = drive(0..0);
        assert_eq!(hashes(&before), (1..4252).map(|hash| (hash, 0, false)).collect::<Vec<_>>());
        let others: Vec<_> = (4000..4300).map(|hash| of(&compute(hash))).collect();
        let names: Vec<u8> = others.iter().flat_map(|p| name_of(p, false).to_le_bytes()).collect();
        assert_eq!(hashes(&frequent(&names, &others, &before, true)), (4252..4300).map(|hash| (hash, 0, false)).collect::<Vec<_>>());
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn racing_notes_write_once_before_recency_in_both_modes() {
        let at = folder("drawn-workers");
        for asynchronous in [false, true] {
            let (mut drawn, _) = Drawn::open(&at).unwrap();
            drawn.asynchronous = asynchronous;
            let words = compute(14);
            let p = of(&words);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| drawn.note(&p, false, &words));
                }
            });
            drawn.lately(&[name_of(&p, false)]);
            drop(drawn);
            let bytes = std::fs::read(at.join(FILE)).unwrap();
            let said = Said::of(&bytes);
            assert_eq!(said.lists, [(1, vec![0])]);
            assert_eq!(bytes.len(), TAG.len() + BEFORE * 2 + words.len() + 32);
            std::fs::remove_dir_all(&at).unwrap();
        }
    }

    #[test]
    fn what_was_drawn_with_is_known_the_next_time() {
        let at = folder("drawn");
        let (drawn, before) = Drawn::open(&at).expect("a list");
        assert!(before.is_empty() && drawn.len() == 0);
        for (words, quad) in [(compute(7), false), (pair(1, 2), false), (pair(1, 2), true), (compute(7), false)] {
            drawn.note(&of(&words), quad, &words);
        }
        assert_eq!(drawn.len(), 3);
        drop(drawn);
        let all = [(7, 0, false), (1, 2, false), (1, 2, true)];
        let (drawn, before) = Drawn::open(&at).expect("a list");
        assert_eq!(hashes(&before), all);
        // What is known is not written again.
        drawn.note(&of(&compute(7)), false, &compute(7));
        drop(drawn);
        let path = at.join(FILE);
        let len = std::fs::metadata(&path).unwrap().len();
        // Killed while it wrote the last one: the others stay, and what comes goes behind them.
        OpenOptions::new().write(true).open(&path).unwrap().set_len(len - 1).unwrap();
        let (drawn, before) = Drawn::open(&at).expect("a list");
        assert_eq!(hashes(&before), all[..2]);
        drawn.note(&of(&pair(1, 2)), true, &pair(1, 2));
        drop(drawn);
        assert_eq!((hashes(&Drawn::open(&at).expect("a list").1), std::fs::metadata(&path).unwrap().len()), (all.to_vec(), len));
        // Something else under its name begins anew.
        std::fs::write(&path, b"something else").unwrap();
        assert!(Drawn::open(&at).expect("a list").1.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), TAG);
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn what_was_drawn_with_last_comes_first() {
        let at = folder("lately");
        let names = |all: &[u64]| all.iter().map(|&h| name_of(&of(&compute(h)), false)).collect::<Vec<_>>();
        let open = || {
            let (drawn, all) = Drawn::open(&at).expect("a list");
            (drawn, all.iter().map(|(p, _)| p.compute.unwrap()).collect::<Vec<_>>())
        };
        let note = |d: &Drawn, all: &[u64]| all.iter().for_each(|&h| _ = d.note(&of(&compute(h)), false, &compute(h)));
        let (drawn, _) = open();
        note(&drawn, &[1, 2, 3, 4, 5]);
        drawn.lately(&[]);
        drawn.lately(&names(&[5, 2]));
        note(&drawn, &[6]);
        // (Nobody described 99.)
        drawn.lately(&names(&[3, 99, 6]));
        note(&drawn, &[7]);
        drop(drawn);
        let path = at.join(FILE);
        let have = std::fs::read(&path).unwrap();
        assert_eq!(open().1, [3, 6, 7, 5, 2, 1, 4]);
        assert_eq!(std::fs::read(&path).unwrap(), have, "nothing was to be done");
        // A version that knows no lists reads each record as a description, and passes over what is none.
        let (mut rest, mut kinds) = (&have[TAG.len()..], Vec::new());
        while let Some((words, kind)) = one(rest) {
            rest = &rest[BEFORE + words.len()..];
            kinds.push((kind, created::pipeline(words).is_ok()));
        }
        assert!(rest.is_empty() && kinds.iter().all(|(kind, reads)| (*kind != USED) == *reads), "{kinds:?}");
        // Too much of lists: the file is written anew in the order they say. What was met then and not drawn with since goes behind.
        let (drawn, _) = open();
        drawn.lately(&vec![names(&[3])[0]; LISTS / 16 + 1]);
        drop(drawn);
        assert!(std::fs::metadata(&path).unwrap().len() > LISTS as u64);
        let order = [3, 6, 5, 2, 1, 4, 7];
        let (drawn, all) = open();
        assert_eq!(all, order);
        assert!(std::fs::metadata(&path).unwrap().len() < 1000 && !path.with_extension("new").exists());
        note(&drawn, &[8, 3]);
        drop(drawn);
        assert_eq!(open().1, [&order[..], &[8]].concat());
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn what_is_near_to_what_was_drawn_with_is_compiled_first() {
        let all = [pair(8, 9), pair(1, 9), compute(7), pair(1, 4), pair(1, 2), pair(3, 4)].map(|w| of(&w));
        let drawn = vec![(of(&pair(1, 2)), true), (of(&pair(3, 4)), false)];
        // (In one form drawn with, in the other not yet.)
        let whole = [(1, 2, true), (3, 4, false), (1, 4, false), (1, 2, false), (1, 9, false), (8, 9, false), (7, 0, false)];
        // One faded, so all of its kind may; a compute program draws nothing.
        let masked = [(3, 4, true), (1, 4, true), (1, 9, true), (8, 9, true)];
        let fast = in_order_fast(all.to_vec(), drawn.clone(), StateScan::Fixed);
        let came = in_order(all.to_vec(), drawn);
        let names = |order: &[(u8, Wanted)]| order.iter().map(|(tier, (p, quad))| (*tier, name_of(p, *quad))).collect::<Vec<_>>();
        assert_eq!(names(&came), names(&fast));
        assert!(came.is_sorted_by_key(|(when, _)| *when));
        let hashes = |came: Vec<(u8, Wanted)>| hashes(&came.into_iter().map(|(_, of)| of).collect::<Vec<_>>());
        assert_eq!(hashes(came), [&whole[..], &masked].concat());
        // Nothing did, or only what draws into something else.
        assert_eq!(hashes(in_order(vec![of(&pair(1, 2))], Vec::new())), [(1, 2, false)]);
        let mut other = of(&pair(3, 4));
        other.graphics.as_mut().unwrap().depth_format.0 = 20;
        assert_eq!(hashes(in_order(vec![of(&pair(1, 2))], vec![(other, true)])), [(3, 4, true), (1, 2, false)]);
        // The world's fade in a first start, too.
        let mut world = of(&pair(5, 6));
        let g = world.graphics.as_mut().unwrap();
        g.targets.NumRenderTargets = 3;
        g.targets.RTFormats[..3].iter_mut().zip(WORLD[2]).for_each(|(to, f)| to.0 = *f);
        g.depth_format.0 = WORLD_DEPTH;
        assert_eq!(hashes(in_order(vec![of(&pair(1, 2)), world], Vec::new())), [(1, 2, false), (5, 6, false), (5, 6, true)]);
    }

    #[test]
    fn a_line_names_what_play_asked_for_since_the_last_one() {
        let now = Instant::now();
        let asked = |hash: u64, quad, ago| Asked {
            when: now.checked_sub(Duration::from_millis(ago)).unwrap(), name: Name::from(hash), whole: 0, quad, programs: [None, Some(hash), None, Some(9)],
        };
        let mut stands = Stands::default();
        let tier = |of: &Asked| format!("tier {}", of.name);
        // What stood until somebody plays was the start's.
        assert_eq!(stands.look(now, 700_000_000, tier), None);
        stands.ask(asked(1, true, 40));
        assert_eq!(stands.look(now, 700_000_000, tier), None);
        stands.ask(asked(2, false, 5));
        assert_eq!(
            stands.look(now, 784_000_000, tier).as_deref(),
            Some("pipelines from disk stood still at Windows' file for 84.0 ms, 84.0 since play began; of what play had asked for and the start had not, one of 2: \
                  ms=0000000000000002 ps=0000000000000009 (tier 2, asked for 5 ms ago); \
                  ms=0000000000000001 ps=0000000000000009 (with the quad mask, tier 1, asked for 40 ms ago)")
        );
        assert_eq!(stands.look(now, 784_000_000, tier), None);
        assert_eq!(
            stands.look(now, 804_500_000, tier).as_deref(),
            Some("pipelines from disk stood still at Windows' file for 20.5 ms, 104.5 since play began; play had asked for none that the start had not")
        );
        // Only the latest are named, and the log does not fill up with it.
        (0..20).for_each(|hash| stands.ask(asked(hash, false, 0)));
        let line = stands.look(now, 805_500_000, tier).unwrap();
        assert!(line.contains("one of 20: ms=0000000000000013 ") && line.ends_with("; and 12 before these") && !line.contains("tier 11,"), "{line}");
        let lines = (1..100).filter(|n| stands.look(now, 805_500_000 + n * 1_000_000, tier).is_some()).count();
        assert_eq!(lines, Stands::LINES - 3);
    }

    #[test]
    fn a_pipeline_that_stood_has_the_tier_of_the_best_list_it_is_in() {
        let at = folder("drawn-tiers");
        let _ = std::fs::remove_dir_all(&at);
        let (drawn, _) = Drawn::open(&at).unwrap();
        for hash in [1, 2, 3] {
            drawn.note(&of(&pair(hash, 9)), false, &pair(hash, 9));
        }
        drawn.lately(&[name_of(&of(&pair(3, 9)), false)]);
        // (What this run meets first is of no earlier one.)
        assert!(drawn.before.is_empty());
        drop(drawn);
        let (drawn, _) = Drawn::open(&at).unwrap();
        let tier = |name, whole| drawn.tier(&Asked { when: Instant::now(), name, whole, quad: name != whole, programs: [None; 4] });
        let [whole, masked] = [false, true].map(|quad| name_of(&of(&pair(3, 9)), quad));
        assert_eq!(tier(whole, whole), "drawn with in earlier runs, number 1 of 3 by how lately");
        assert_eq!(tier(masked, whole), "drawn with whole in earlier runs, number 1 of 3 by how lately");
        let first = name_of(&of(&pair(1, 9)), false);
        assert_eq!(tier(first, first), "drawn with in earlier runs, number 2 of 3 by how lately");
        let often = Name::from_le_bytes(OFTEN.as_chunks::<16>().0[6]);
        assert_eq!([tier(often, often), tier(5, often)], [format!("others drew with it, number 7 of {} by how often", OFTEN.len() / 16), format!("others drew with it, number 7 of {} by how often", OFTEN.len() / 16)]);
        assert_eq!(tier(5, 5), "in no list");
        drop(drawn);
        std::fs::remove_dir_all(&at).unwrap();
    }

    #[test]
    fn driving_entries_precede_general_often_list() {
        let stall = of(&compute(0x2208774ed8919ab6));
        let general = of(&compute(0x1234));
        let names = name_of(&general, false).to_le_bytes();
        let (priority, others) = frequent_split(&names, [&general, &stall], &[], true, true);
        assert_eq!(hashes(&priority), [(0x2208774ed8919ab6, 0, false)]);
        assert_eq!(hashes(&others), [(0x1234, 0, false)]);
        let (priority, others) = frequent_split(&names, [&general, &stall], &[], false, true);
        assert!(priority.is_empty());
        assert_eq!(hashes(&others), [(0x1234, 0, false)]);
    }
}
