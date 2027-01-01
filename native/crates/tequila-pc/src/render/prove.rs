//! Whether a program of ours does what the title's own does, asked in the game (`docs/PC_RENDER.md`, "Proving our programs").
//!
//! The reference for a swap or a Native override is the pack's unmodified form 0. Otherwise it is the title's translation ([`pack::TITLES`]). With
//! `LARP_PC_RENDER_PROVE=1` (or hashes with `+` between them) some of the calls that run such a program are made three times, on the same inputs and
//! into the same memory: what they may write is put aside; the reference runs, its results are copied out and what was there is put back;
//! the same once more, to learn what of it is an accident of the order threads run in; then ours runs as it always does, and the game goes on with
//! that. Some frames later a thread compares the three ([`super::super::compared`]) and writes a line for each thing the call wrote to `proofs.txt`.
//! Nothing depends on two runs of the game being alike.
//!
//! What a program that is not the same was given and what came of it goes into a folder of its own, whole: the bytes of its constants, its
//! views and its results, with a list that says what is what.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use super::super::compared::{Found, Texels, Verdict};
use super::super::pack::{PROVE_FIRST, PROVE_PIXEL, Pack, TITLES};
use super::super::{created, device, sheet};
use super::*;
use crate::render::desc::Stage;

/// The most bytes one call may write, and all that wait for the card.
const ONE: u64 = 400 << 20;
const FLYING: u64 = 640 << 20;
/// The bytes of a program's constants that are always kept, and those of a view of one that is kept whole.
const CONSTANTS: u64 = 64 << 10;
const VIEW: u64 = 64 << 20;
const INPUTS: u64 = 768 << 20;
/// Folders for one program, and bytes in all of them.
const FOLDERS: u32 = 2;
const DISK: u64 = 8 << 30;
/// Threads that compare.
const THREADS: usize = 3;
/// In front of the call; behind the title's program, once and again; behind ours.
const BEFORE: usize = 0;
const TITLE: usize = 1;
const AGAIN: usize = 2;
const OURS: usize = 3;

/// What is wanted.
struct Wanted {
    folder: PathBuf,
    /// Calls of one program.
    most: u32,
    /// Programs whose inputs are kept whole at the first chance.
    whole: Vec<u64>,
    /// The pipeline form to use as a reference for each candidate.
    there: BTreeMap<(u64, Stage), u8>,
    /// A live device owns the descriptions. Recorder tests use synthetic object numbers.
    describe: fn(usize) -> Option<Arc<[u8]>>,
}

/// What became of a program so far.
#[derive(Default)]
struct Turn {
    frame: u64,
    /// Its calls in this frame and in the one before.
    seen: u32,
    before: u32,
    asked: u32,
    last: Option<Instant>,
    differs: bool,
    folders: u32,
    failures: BTreeSet<String>,
}

static ON: AtomicBool = AtomicBool::new(false);
static WANTED: Mutex<Option<Arc<Wanted>>> = Mutex::new(None);
static TURNS: Mutex<BTreeMap<(u64, Stage), Turn>> = Mutex::new(BTreeMap::new());
static WAITING: AtomicU64 = AtomicU64::new(0);
static WRITTEN: AtomicU64 = AtomicU64::new(0);
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether anything is to be proved.
#[inline]
pub(super) fn on() -> bool {
    ON.load(Relaxed)
}

fn hashes(of: &str) -> Vec<u64> {
    of.split(|c: char| !c.is_ascii_hexdigit()).filter(|h| h.len() == 16).filter_map(|h| u64::from_str_radix(h, 16).ok()).collect()
}

fn selection(what: &str) -> Option<Vec<u64>> {
    match what.trim() {
        "" | "0" => None,
        "1" => Some(Vec::new()),
        names => {
            let named = hashes(names);
            (!named.is_empty()).then_some(named)
        }
    }
}

/// Reads the switches. Returned: the compute programs whose other form is wanted, to be made with the pipelines.
pub(crate) fn asked(pack: &Pack) -> Vec<(u64, u8)> {
    let said = |name: &str| std::env::var(name).unwrap_or_default();
    let Some(named) = selection(&said("LARP_PC_RENDER_PROVE")) else { return Vec::new() };
    let folder = std::env::var_os("LARP_PC_RENDER_PROVE_TO").map_or_else(|| std::env::temp_dir().join("tequila-proofs"), Into::into);
    let most = said("LARP_PC_RENDER_PROVE_MOST").trim().parse().unwrap_or(48);
    begin(pack, named, folder, most, hashes(&said("LARP_PC_RENDER_PROVE_WHOLE")), device::described)
}

/// Only called after the proof switch. Ask the same pack as the workers so all
/// vendor, binding, exclusion and swap precedence rules apply. A forced title
/// has its own bindings and must not be mistaken for a Native override.
fn references(pack: &Pack, named: &[u64]) -> BTreeMap<(u64, Stage), u8> {
    let chosen = |hash| named.is_empty() || named.contains(&hash);
    let mut there: BTreeMap<_, _> = pack.seconds()
        .filter(|&(hash, stage, form)| form == TITLES && matches!(stage, Stage::Compute | Stage::Pixel) && chosen(hash))
        .map(|(hash, stage, form)| ((hash, stage), form))
        .collect();
    for (hash, stage) in pack.programs() {
        // The recorder only replays whole-pixel draws.
        if stage == Stage::Quad || !chosen(hash) {
            continue;
        }
        let form = if stage == Stage::Pixel { PROVE_PIXEL } else { PROVE_FIRST };
        let Some(original) = pack.second(hash, stage, form) else { continue };
        let (original, active) = match (original, pack.program(hash, stage)) {
            (Ok(original), Ok(active)) => (original, active),
            (Err(why), _) | (_, Err(why)) => {
                tracing::warn!("{hash:016x} {stage:?} NOT PROVED: {why}");
                there.remove(&(hash, stage));
                continue;
            }
        };
        if !Arc::ptr_eq(&active.bindings, &original.bindings) {
            there.remove(&(hash, stage));
        } else if !std::ptr::eq(&*active.code, &*original.code) && *active.code != *original.code {
            there.insert((hash, stage), form);
        }
    }
    there
}

fn begin(pack: &Pack, named: Vec<u64>, folder: PathBuf, most: u32, whole: Vec<u64>, describe: fn(usize) -> Option<Arc<[u8]>>) -> Vec<(u64, u8)> {
    if let Err(e) = std::fs::create_dir_all(&folder) {
        tracing::warn!("PC renderer: nothing is proved: {}: {e}", folder.display());
        return Vec::new();
    }
    let there = references(pack, &named);
    let originals = there.values().filter(|&&form| form != TITLES).count();
    tracing::info!("PC renderer: {originals} overrides against pack form 0, {} programs against the title's own, proofs in {}", there.len() - originals, folder.display());
    if there.is_empty() {
        return Vec::new();
    }
    let compute = there.iter().filter_map(|(&(hash, stage), &form)| (stage == Stage::Compute).then_some((hash, form))).collect();
    *locked(&WANTED) = Some(Arc::new(Wanted { folder, most, whole, there, describe }));
    ON.store(true, Relaxed);
    compute
}

/// Whether this call of a program is one to prove, and whether its inputs are wanted whole. (A program has its first few turns at once, the others
/// now and then, each at another of its calls in the frame.)
fn turn(wanted: &Wanted, hash: u64, stage: Stage, frame: u64) -> Option<bool> {
    let mut turns = locked(&TURNS);
    let t = turns.entry((hash, stage)).or_default();
    if t.frame != frame {
        (t.frame, t.before, t.seen) = (frame, t.seen, 0);
    }
    let call = t.seen;
    t.seen += 1;
    let (wait, room) = match t.asked {
        0..4 => (0, FLYING),
        4..12 => (2, FLYING / 2),
        _ => (8, FLYING / 4),
    };
    let its = (t.asked.wrapping_mul(0x9e37_79b1) >> 8) % t.before.max(1);
    if t.asked >= wanted.most
        || call != its && call < t.before
        || t.last.is_some_and(|l| l.elapsed() < Duration::from_secs(wait))
        || WAITING.load(Relaxed) >= room
    {
        return None;
    }
    (t.asked, t.last) = (t.asked + 1, Some(Instant::now()));
    Some(t.folders < FOLDERS && (t.differs || wanted.whole.contains(&hash)))
}

/// A call as the card is to make it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Call {
    Groups([u32; 3], Option<u64>),
    Draw(Work),
}

/// The replacement's arguments that the title's own calls may change.
#[derive(Default)]
struct Overrides {
    first_word: Option<u32>,
    first_group: u32,
}

impl Overrides {
    fn swap(&mut self, word: &mut Option<u32>, group: &mut u32) {
        std::mem::swap(&mut self.first_word, word);
        std::mem::swap(&mut self.first_group, group);
    }
}

/// Something a call reads or writes.
enum What {
    Texture(Arc<Tex>),
    /// Bytes at a title address.
    Bytes(u64),
}

struct Item {
    names: String,
    what: What,
    /// Of the view that writes it.
    format: u32,
    /// Where it lies in the copies.
    at: u64,
    bytes: u64,
    /// Of a texture: its levels, slices and planes, each with its rows and the bytes of one that count.
    parts: Vec<(D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32, u64)>,
    written: bool,
}

impl Item {
    fn of(device: &ID3D12Device, names: String, what: What, format: u32, mut bytes: u64, written: bool) -> Item {
        let mut parts = Vec::new();
        if let What::Texture(t) = &what {
            // SAFETY: plain queries of a live texture.
            unsafe {
                let desc = t.resource.GetDesc();
                let slices = if desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D { 1 } else { u32::from(desc.DepthOrArraySize) };
                let n = u32::from(desc.MipLevels) * slices * t.planes.max(1);
                let (mut feet, mut rows, mut row) = (vec![Default::default(); n as usize], vec![0; n as usize], vec![0; n as usize]);
                device.GetCopyableFootprints(&desc, 0, n, 0, Some(feet.as_mut_ptr()), Some(rows.as_mut_ptr()), Some(row.as_mut_ptr()), Some(&mut bytes));
                parts = feet.into_iter().zip(rows).zip(row).map(|((f, rows), row)| (f, rows, row)).collect();
            }
        }
        Item { names, what, format, at: 0, bytes, parts, written }
    }

    /// The format its numbers are stored in. (A typeless one says nothing: then what the view says.)
    fn texels(&self, part: usize) -> Texels {
        match &self.what {
            // (Those of a view of plain bytes are words: its format is a stand-in.)
            What::Bytes(_) if self.format == DXGI_FORMAT_R32_TYPELESS.0 as u32 => Texels::Word,
            What::Bytes(_) => Texels::of(self.format),
            What::Texture(t) if t.planes > 1 => [Texels::Floats(1), Texels::Whole(1, 1)][usize::from(part >= self.parts.len() / t.planes as usize)],
            What::Texture(t) => [t.format, self.format, self.parts[part].0.Footprint.Format.0 as u32].map(Texels::of).into_iter().find(|t| *t != Texels::Word).unwrap_or(Texels::Word),
        }
    }

    fn says(&self) -> String {
        match &self.what {
            What::Texture(t) => {
                let s = &t.title;
                format!("{} tex{} {}x{}x{} levels {} samples {} format {} as {}", self.names, t.id, s.width, s.height, s.depth, s.mips, s.samples, t.format, self.format)
            }
            What::Bytes(address) => format!("{} bytes {address:#x}+{:#x} as {}", self.names, self.bytes, self.format),
        }
    }
}

/// A call that is proved: what it writes and reads, and the copies.
struct Case {
    hash: u64,
    form: u8,
    stage: Stage,
    said: String,
    whole: bool,
    items: Vec<Item>,
    /// By [`BEFORE`] and on. (What is only read is in the first alone.)
    back: Vec<ID3D12Resource>,
    /// What was there before, on the card: of each item that is written.
    aside: Vec<Option<ID3D12Resource>>,
    /// Bytes in [`WAITING`].
    bytes: u64,
    lists: Arc<dyn Lists>,
    /// Ours ran too.
    ran: bool,
    when: Instant,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Case {}

/// Goes to the threads when nobody records with it any more, whatever came between.
pub(super) struct Proof(Option<Case>);

impl Drop for Proof {
    fn drop(&mut self) {
        if let Some(mut case) = self.0.take() {
            case.when = Instant::now();
            WAITING.fetch_add(case.bytes, Relaxed);
            if let Err(e) = to_compare().send(case) {
                std::mem::forget(e);
            }
        }
    }
}

/// The place of a part of a texture, and that of its copy in a buffer.
fn end(resource: &ID3D12Resource, part: u32) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: the copy borrows the resource for the call; nothing is counted or let go.
        pResource: unsafe { std::mem::transmute_copy(resource) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: part },
    }
}

/// Memory of the card for a copy of what `of` describes, both written and read with no other barriers than ours. (One made in a state of the
/// older kind would have to change that between the two.)
fn like(device: &ID3D12Device, of: &D3D12_RESOURCE_DESC) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: of.Dimension,
        Width: of.Width,
        Height: of.Height,
        DepthOrArraySize: of.DepthOrArraySize,
        MipLevels: of.MipLevels,
        Format: of.Format,
        SampleDesc: of.SampleDesc,
        Layout: of.Layout,
        Flags: of.Flags,
        ..Default::default()
    };
    let layout = if of.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER { D3D12_BARRIER_LAYOUT_UNDEFINED } else { D3D12_BARRIER_LAYOUT_COMMON };
    let mut made: Option<ID3D12Resource> = None;
    let device: ID3D12Device10 = device.cast().map_err(err("a device that knows barriers"))?;
    // SAFETY: a plain creation; the description lives for the call.
    unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, layout, None, None, None, &mut made) }.map_err(err("room to put something aside in"))?;
    made.ok_or_else(|| "no room to put something aside in".to_owned())
}

impl Case {
    /// Room for the copies.
    fn make(&mut self, device: &ID3D12Device) -> Result<(), String> {
        let mut at = 0u64;
        for written in [true, false] {
            for i in self.items.iter_mut().filter(|i| i.written == written) {
                i.at = at.next_multiple_of(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT.into());
                at = i.at + i.bytes;
            }
            if written {
                self.bytes = at;
            }
        }
        if self.bytes > ONE {
            return Err(format!("it writes {} MiB", self.bytes >> 20));
        }
        self.back.push(sheet::buffer(device, at.max(4), D3D12_HEAP_TYPE_READBACK)?);
        for _ in TITLE..=OURS {
            self.back.push(sheet::buffer(device, self.bytes.max(4), D3D12_HEAP_TYPE_READBACK)?);
        }
        for i in &self.items {
            // SAFETY: a plain query of a live texture.
            let desc = match &i.what {
                What::Bytes(_) => super::super::space::buffer_desc(i.bytes, D3D12_RESOURCE_FLAG_NONE),
                What::Texture(t) => unsafe { t.resource.GetDesc() },
            };
            self.aside.push(if i.written { Some(like(device, &desc)?) } else { None });
        }
        Ok(())
    }
}

impl Recorder {
    /// Everything of ours a call can write, by the names of the views; and what it reads, if that is wanted.
    unsafe fn written_and_read(&mut self, pipe: Pipe, plans: [&Plan; 2], whole: bool) -> Result<Vec<Item>, String> {
        let r = self.shared();
        // SAFETY: the caller's, all the way down.
        unsafe {
            let roots = pipe.roots(self.ctx).ok_or("no layout")?;
            let n = usize::from(pipe != Pipe::Graphics);
            let mut entries: BTreeMap<(u8, u32), char> = BTreeMap::new();
            for plan in plans {
                for s in &plan.stages {
                    if !s.root_uavs.is_empty() {
                        return Err("it writes through a root view".into());
                    }
                    entries.extend(s.cbvs.iter().map(|v| ((v.slot, v.entry), 'b')));
                    entries.extend(s.raw_srvs.iter().map(|v| ((v.slot, v.entry), 'r')));
                    entries.extend(s.srvs.iter().flat_map(|run| &run.views).map(|(_, v)| ((v.slot, v.entry), 't')));
                    entries.extend(s.uavs.iter().flat_map(|run| &run.views).map(|(_, v)| ((v.slot, v.entry), 'u')));
                }
            }
            for &at in plans.iter().flat_map(|p| &p.slot_entries) {
                entries.entry(at).or_insert('n');
            }
            let mut textures: BTreeMap<u32, (String, Arc<Tex>, u32, bool)> = BTreeMap::new();
            let mut bytes: Vec<(u64, u64, String, u32, bool)> = Vec::new();
            for ((slot, entry), kind) in entries {
                let Some(i) = roots.table_at(slot) else { continue };
                let record = self.cell(n, i, entry).record;
                if record == 0 {
                    continue;
                }
                let name = format!("{kind}{slot}.{entry}");
                let (written, format, object) = match r.views.read(record) {
                    Some(Says::Constant { .. }) => (false, 0, None),
                    Some(Says::Shader { resource, desc }) => (false, desc.map_or(0, |d| d[0]), Some(resource.object)),
                    Some(Says::Unordered { resource, desc }) => (true, desc.map_or(0, |d| d[0]), Some(resource.object)),
                    Some(Says::Placed { unordered, desc, .. }) => {
                        let address = u64::from(desc[10]) | u64::from(desc[11]) << 32;
                        (unordered, desc[0], r.textures.target_at(address).or_else(|| r.textures.copied_at(address)))
                    }
                    None => continue,
                };
                if let Some((address, len)) = r.views.bytes_shown(record) {
                    let constants = kind == 'b' || format == 0 && !written && len <= CONSTANTS;
                    if len != 0 && address != 0 && (written || constants || whole) {
                        bytes.push((address, if written { len } else { len.min(VIEW) }, name, format, written));
                    }
                } else if let Some(t) = object.and_then(|o| r.textures.get(o)) {
                    if written || whole && t.title.samples <= 1 && t.bytes() <= VIEW {
                        let t = textures.entry(t.id).or_insert_with(|| (String::new(), t.clone(), format, false));
                        (t.0, t.3) = (format!("{}{}{name}", t.0, if t.0.is_empty() { "" } else { "+" }), t.3 | written);
                    }
                } else if written {
                    return Err(format!("{name} writes something of nobody's: {}", r.of_record(record)));
                }
            }
            if pipe == Pipe::Graphics {
                for (i, b) in self.bound.iter().enumerate() {
                    let t = textures.entry(b.tex.id).or_insert_with(|| (String::new(), b.tex.clone(), b.tex.format, false));
                    (t.0, t.3) = (format!("{}{}o{i}", t.0, if t.0.is_empty() { "" } else { "+" }), true);
                }
            }
            if let Some((.., t, _, _)) = textures.values().find(|(_, t, _, written)| *written && t.title.samples > 1) {
                return Err(format!("it writes texels of {} samples", t.title.samples));
            }
            // Bytes that touch become one.
            bytes.sort_by(|a, b| (!a.4, a.0).cmp(&(!b.4, b.0)));
            let mut joined: Vec<(u64, u64, String, u32, bool)> = Vec::new();
            for b in bytes {
                match joined.last_mut().filter(|a| a.4 == b.4 && b.0 < a.0 + a.1) {
                    Some(a) => {
                        a.1 = a.1.max(b.0 + b.1 - a.0);
                        a.2.push_str(&format!("+{}", b.2));
                        a.3 = if a.3 == b.3 { a.3 } else { 0 };
                    }
                    None => joined.push(b),
                }
            }
            let mut items: Vec<Item> = Vec::new();
            for (names, t, format, written) in textures.into_values() {
                items.push(Item::of(&r.device, names, What::Texture(t), format, 0, written));
            }
            for (address, len, names, format, written) in joined {
                self.reach("bytes to compare", address, len);
                items.push(Item::of(&r.device, names, What::Bytes(address & !3), format, (len + (address & 3)).next_multiple_of(4), written));
            }
            let mut read = 0;
            items.retain(|i| {
                read += if i.written { 0 } else { i.bytes };
                i.written || read <= INPUTS
            });
            if !items.iter().any(|i| i.written) {
                return Err("it writes nothing we know".into());
            }
            Ok(items)
        }
    }

    /// Everything at home, and all that was written there to be seen.
    fn at_home(&mut self, list: &ID3D12GraphicsCommandList7, case: &Case) {
        for i in &case.items {
            if let What::Texture(t) = &i.what {
                self.tracker.visit(t, Range::whole(t));
            }
        }
        self.tracker.memory();
        self.tracker.emit(list);
    }

    fn as_before(&mut self, case: &Case) {
        for i in &case.items {
            if let What::Texture(t) = &i.what {
                self.tracker.after_visit(t, Range::whole(t));
            }
        }
        self.tracker.memory();
    }

    /// Bytes at a title address into a buffer, or out of it.
    unsafe fn bytes_aside(&self, list: &ID3D12GraphicsCommandList7, address: u64, len: u64, other: (&ID3D12Resource, u64), out: bool) {
        if !out {
            self.r.buffers.invalidate(address, len);
        }
        let (mut from, end) = (address, address + len);
        while from < end {
            let Some((buffer, at)) = self.r.space.place_of_any(from) else { return };
            let run = self.r.space.run(from, end - from);
            let there = other.1 + (from - address);
            // SAFETY: runs inside live buffers; the caller's list.
            unsafe {
                if out { list.CopyBufferRegion(other.0, there, buffer, at, run) } else { list.CopyBufferRegion(buffer, at, other.0, there, run) }
            }
            from += run;
        }
    }

    /// What is there now into copy `n`.
    unsafe fn copied_out(&self, list: &ID3D12GraphicsCommandList7, case: &Case, n: usize) {
        for i in case.items.iter().filter(|i| i.written || n == BEFORE) {
            // SAFETY: the textures are at home, the copies as large as they were made for; the caller's list.
            unsafe {
                match &i.what {
                    What::Bytes(address) => self.bytes_aside(list, *address, i.bytes, (&case.back[n], i.at), true),
                    What::Texture(t) => {
                        for (part, (foot, ..)) in i.parts.iter().enumerate() {
                            let mut to = end(&case.back[n], 0);
                            to.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
                            to.Anonymous.PlacedFootprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: i.at + foot.Offset, ..*foot };
                            list.CopyTextureRegion(&to, 0, 0, 0, &end(&t.resource, part as u32), None);
                        }
                    }
                }
            }
        }
    }

    /// What was there before is put aside, or back.
    unsafe fn put_aside(&self, list: &ID3D12GraphicsCommandList7, case: &Case, back: bool) {
        for (i, aside) in case.items.iter().zip(&case.aside).filter_map(|(i, a)| Some((i, a.as_ref()?))) {
            // SAFETY: as above.
            unsafe {
                match &i.what {
                    What::Bytes(address) => self.bytes_aside(list, *address, i.bytes, (aside, 0), !back),
                    What::Texture(t) if back => list.CopyResource(&t.resource, aside),
                    What::Texture(t) => list.CopyResource(aside, &t.resource),
                }
            }
        }
    }

    /// Makes a call with a pipeline and all it wants. `false`: it cannot run.
    unsafe fn call(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe, made: &Made, call: Call) -> bool {
        let r = self.shared();
        // SAFETY: the caller's.
        unsafe {
            match call {
                Call::Groups(groups, indirect) => {
                    let mut parts = parts::of(&made.plan, self.hashes()[0], indirect.is_none().then_some(groups[0]));
                    let (mut cut, mut pairs) = (None, 0);
                    if (parts > 1 || made.paired)
                        && let Some(address) = indirect
                    {
                        self.tracker.emit(list);
                        cut = self.cut(list, &[(address, made.paired)], false);
                        (parts, pairs) = match cut {
                            None => (1, 0),
                            Some(_) if made.paired => (parts.div_ceil(2), parts::PAIRED),
                            Some(_) => (parts, 0),
                        };
                    }
                    for part in 0..parts {
                        self.first_group = part * PART | pairs;
                        if !self.arguments(list, pipe, made, 0) {
                            self.first_group = 0;
                            return false;
                        }
                        self.tracker.emit(list);
                        match (indirect, cut) {
                            (_, Some(at)) => list.ExecuteIndirect(&r.signatures[2], 1, &r.parts.numbers, Parts::place(at, part), None, 0),
                            (None, _) => list.Dispatch((groups[0] - part * PART).min(PART), groups[1].min(PART), groups[2].min(PART)),
                            (Some(address), _) => {
                                if !self.indirect(list, 2, address) {
                                    self.first_group = 0;
                                    return false;
                                }
                            }
                        }
                    }
                    self.first_group = 0;
                }
                Call::Draw(work) => {
                    if self.bind_targets(list).is_err() || !self.arguments(list, pipe, made, 0xf) {
                        return false;
                    }
                    self.tracker.emit(list);
                    match work {
                        Work::Vertices { count, instances, first } => list.DrawInstanced(count, instances, first, 0),
                        Work::Indices { count, instances, first, base } => list.DrawIndexedInstanced(count, instances, first, base, 0),
                        Work::Groups { count } => list.DispatchMesh(count.min(PART), 1, 1),
                        Work::Indirect { kind, address } => return self.indirect(list, kind, address),
                    }
                }
            }
            true
        }
    }

    /// Use the renderer's own pipeline cache and retirement rules. Check the
    /// description against the bound pipeline before changing only its form.
    fn reference(&self, wanted: &Wanted, hash: u64, stage: Stage, form: u8) -> Option<Arc<Made>> {
        let programs = &self.r.programs;
        if stage == Stage::Compute {
            return programs.second(hash, form).cloned();
        }
        let (object, program) = self.program.as_ref()?;
        if form == TITLES {
            return programs.titles(program);
        }
        let words = (wanted.describe)(*object)?;
        let mut of = created::pipeline(&words).ok()?;
        if !program.is_usual(&programs.pipelines.get(&of, false)) {
            return None;
        }
        of.form = form;
        let reference = programs.pipelines.get(&of, false);
        if let Some(why) = reference.failed() {
            // A failed pipeline stays in the cache and may be asked for every draw.
            let mut turns = locked(&TURNS);
            let reported = &mut turns.entry((hash, stage)).or_default().failures;
            if !reported.contains(why) {
                reported.insert(why.to_owned());
                drop(turns);
                tracing::warn!("{hash:016x} {stage:?} NOT PROVED against pack form 0: {why}");
            }
            return None;
        }
        programs.pipelines.want(&reference).then_some(reference)
    }

    /// The call that is about to be made with `made`, everything set, is made with the reference first, twice, if it is one's turn. What
    /// that wrote is taken back, and all is set for ours again. [`Self::proved`] wants to hear when that is recorded.
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(super) unsafe fn prove(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe, made: &Made, call: Call) -> Proof {
        let nothing = Proof(None);
        let Some(wanted) = locked(&WANTED).clone() else { return nothing };
        let r = self.shared();
        // (What the engine asks of the draws it makes would count ours twice more.)
        if pipe == Pipe::Graphics && !self.asking.is_empty() {
            return nothing;
        }
        let Some((_, program)) = self.program.as_ref() else { return nothing };
        let [compute, vertex, pixel] = program.hashes();
        let candidates = match pipe {
            Pipe::Graphics => [(pixel, Stage::Pixel), (vertex, Stage::Vertex), (program.mesh(), Stage::Mesh)],
            _ => [(compute, Stage::Compute), (None, Stage::Vertex), (None, Stage::Mesh)],
        };
        let usual = program.is_usual(made);
        let next = candidates.into_iter().find_map(|(hash, stage)| {
            let hash = hash?;
            let &reference = wanted.there.get(&(hash, stage))?;
            // Raw reflections and shadows can replace the override for this dispatch.
            if !usual && reference != TITLES {
                return None;
            }
            let title = self.reference(&wanted, hash, stage, reference)?;
            let whole = turn(&wanted, hash, stage, r.space.frames())?;
            Some((hash, stage, reference, title, whole))
        });
        let Some((hash, stage, reference, title, whole)) = next else { return nothing };
        let form = if usual { 0 } else if raw_shadows::asked() { pack::RAW_SHADOWS } else { pack::REFLECTIONS };
        let mut said = format!("frame {} list {} {pipe:?} {}", r.space.frames(), self.number, program.names());
        if reference != TITLES {
            said.push_str(" override vs pack form 0");
        }
        _ = match call {
            Call::Groups(g, None) => write!(said, " groups {} {} {}", g[0], g[1], g[2]),
            Call::Groups(_, Some(a)) => write!(said, " groups at {a:#x}"),
            Call::Draw(work) => write!(said, " {work:?}"),
        };
        // SAFETY: the caller's; everything the lists work with is in the case, which stays until the card is through with it.
        unsafe {
            let items = self.written_and_read(pipe, [&made.plan, &title.plan], whole);
            let mut case = Case {
                hash,
                form,
                stage,
                said,
                whole,
                items: Vec::new(),
                back: Vec::new(),
                aside: Vec::new(),
                bytes: 0,
                lists: r.lists.clone(),
                ran: false,
                when: Instant::now(),
            };
            if let Some(roots) = pipe.roots(self.ctx) {
                let words = pipe.values().1;
                let words: Vec<String> = (0..usize::from(roots.constants.1)).map(|i| format!("{:08x}", ctx!(self, words + 4 * i, u32))).collect();
                _ = write!(case.said, " constants {}: {}", roots.constants.0, words.join(" "));
            }
            let there = items.and_then(|items| {
                case.items = items;
                if let Call::Groups(_, Some(address)) = call {
                    let address = r.space.title_address(address);
                    case.items.push(Item::of(&r.device, "arguments".into(), What::Bytes(address), 0, 12, false));
                }
                case.make(&r.device)
            });
            if let Err(why) = there {
                say(&wanted, &format!("{hash:016x} {stage:?} form {form} NOT PROVED: {why} | {}", case.said));
                return nothing;
            }
            self.at_home(list, &case);
            self.copied_out(list, &case, BEFORE);
            self.put_aside(list, &case, false);
            self.as_before(&case);
            let mut ours = Overrides::default();
            ours.swap(&mut self.first_word, &mut self.first_group);
            let mut complete = true;
            for n in [TITLE, AGAIN] {
                let ran = self.call(list, pipe, &title, call);
                self.at_home(list, &case);
                self.copied_out(list, &case, n);
                self.tracker.memory();
                self.tracker.emit(list);
                self.put_aside(list, &case, true);
                self.as_before(&case);
                if !ran {
                    say(&wanted, &format!("{hash:016x} {stage:?} form {form} NOT PROVED: the reference does not run | {}", case.said));
                    complete = false;
                    break;
                }
            }
            // The first part uses this binding, including the paired bit of the group base.
            ours.swap(&mut self.first_word, &mut self.first_group);
            if pipe == Pipe::Graphics {
                _ = self.bind_targets(list);
            }
            self.arguments(list, pipe, made, if pipe == Pipe::Graphics { 0xf } else { 0 });
            self.tracker.emit(list);
            self.worked = true;
            // A failed replay still owns copies referenced by the list. Retire
            // them through Proof::drop without comparing an unwritten buffer.
            let proof = Proof(Some(case));
            if complete { proof } else { nothing }
        }
    }

    /// Ours is recorded.
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(super) unsafe fn proved(&mut self, list: &ID3D12GraphicsCommandList7, mut proof: Proof) {
        if let Some(case) = &mut proof.0 {
            self.at_home(list, case);
            // SAFETY: the caller's.
            unsafe { self.copied_out(list, case, OURS) };
            self.as_before(case);
            case.ran = true;
        }
    }
}

/// For the tests: [`asked`] without the switches, whether anything waits for the card or a thread, and nothing asked any more.
#[cfg(test)]
pub(super) fn asked_for(pack: &Pack, folder: &std::path::Path) -> Vec<(u64, u8)> {
    begin(pack, Vec::new(), folder.to_owned(), 8, Vec::new(), |_| None)
}
#[cfg(test)]
pub(super) fn waits() -> u64 {
    WAITING.load(Relaxed)
}
#[cfg(test)]
pub(super) fn turns_anew() {
    ON.store(false, Relaxed);
    locked(&TURNS).clear();
    NUMBER.store(0, Relaxed);
}

/// The threads that compare.
fn to_compare() -> Sender<Case> {
    static TO: OnceLock<Mutex<Sender<Case>>> = OnceLock::new();
    let to = TO.get_or_init(|| {
        let (to, from) = channel();
        let from = Arc::new(Mutex::new(from));
        for i in 0..THREADS {
            let from: Arc<Mutex<Receiver<Case>>> = from.clone();
            let work = move || {
                loop {
                    let Ok(case) = locked(&from).recv() else { return };
                    compare(case);
                }
            };
            if let Err(e) = std::thread::Builder::new().name(format!("pc-prove-{i}")).spawn(work) {
                tracing::warn!("PC renderer: nothing is compared: {e}");
            }
        }
        Mutex::new(to)
    });
    locked(to).clone()
}

/// Puts a line under the others.
fn say(wanted: &Wanted, line: &str) {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = locked(&ONE);
    let to = wanted.folder.join("proofs.txt");
    let done = std::fs::OpenOptions::new().create(true).append(true).open(&to).and_then(|mut f| std::io::Write::write_all(&mut f, format!("{line}\n").as_bytes()));
    if let Err(e) = done {
        tracing::warn!("PC renderer: {}: {e}", to.display());
    }
}

/// A copy the card is through with, in the processor's memory.
struct Copied<'a> {
    of: &'a ID3D12Resource,
    at: *const u8,
    len: usize,
}

impl<'a> Copied<'a> {
    fn of(of: &'a ID3D12Resource) -> Result<Copied<'a>, String> {
        let mut at = std::ptr::null_mut();
        // SAFETY: a buffer in memory the processor reads, mapped whole.
        let len = unsafe {
            of.Map(0, None, Some(&mut at)).map_err(err("a copy to compare"))?;
            of.GetDesc().Width as usize
        };
        Ok(Copied { of, at: at.cast::<u8>().cast_const(), len })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: mapped until this goes; nobody writes it any more.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl Drop for Copied<'_> {
    fn drop(&mut self) {
        // SAFETY: mapped in `of`.
        unsafe { self.of.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 })) };
    }
}

fn compare(case: Case) {
    let began = Instant::now();
    while !case.lists.through(case.when) {
        std::thread::sleep(Duration::from_millis(15));
        if began.elapsed() > Duration::from_secs(120) {
            // (Somebody records a list that never ends, or the card stands still: it stays.)
            std::mem::forget(case);
            return;
        }
    }
    let of_all = case.bytes;
    if case.ran
        && let Some(wanted) = locked(&WANTED).clone()
        && let Err(why) = compared(&wanted, &case)
    {
        say(&wanted, &format!("{:016x} NOT PROVED: {why}", case.hash));
    }
    drop(case);
    WAITING.fetch_sub(of_all, Relaxed);
}

fn compared(wanted: &Wanted, case: &Case) -> Result<(), String> {
    let number = NUMBER.fetch_add(1, Relaxed);
    let copies: Vec<Copied> = case.back.iter().map(Copied::of).collect::<Result<_, _>>()?;
    of_copies(wanted, case, number, [BEFORE, TITLE, AGAIN, OURS].map(|n| copies[n].bytes()))
}

/// The rows of a part of an item, without what lies between them.
fn rows<'a>(item: &'a Item, part: usize, copies: [&'a [u8]; 4]) -> impl Iterator<Item = (u32, [&'a [u8]; 4])> {
    let (foot, rows, row) = item.parts[part];
    let (from, pitch) = (item.at + foot.Offset, u64::from(foot.Footprint.RowPitch));
    (0..rows * foot.Footprint.Depth.max(1)).map(move |y| {
        let at = (from + u64::from(y) * pitch) as usize;
        (y, copies.map(|c| c.get(at..at + row as usize).unwrap_or(&[])))
    })
}

fn of_copies(wanted: &Wanted, case: &Case, number: u64, copies: [&[u8]; 4]) -> Result<(), String> {
    let mut lines = String::new();
    let mut worst = Verdict::Same;
    let head = format!("{:016x} {:?} form {} #{number}", case.hash, case.stage, case.form);
    for item in case.items.iter().filter(|i| i.written) {
        // (The levels of a texture beside each other: what a program writes is one of them as a rule, or each a little.)
        let parts = item.parts.len().max(1);
        let mut still = 0;
        for part in 0..parts {
            let mut found = Found::new(item.texels(part.min(item.parts.len().saturating_sub(1))));
            if item.parts.is_empty() {
                let (from, to) = (item.at as usize, (item.at + item.bytes) as usize);
                let all = copies.map(|c| &c[from..to]);
                found.size(all);
                found.sized();
                found.row(0, all);
                found.things(all);
            } else {
                rows(item, part, copies).step_by(3).for_each(|(_, row)| found.size(row));
                found.sized();
                rows(item, part, copies).for_each(|(y, row)| found.row(y, row));
            }
            if found.changed == [0; 2] && found.own == 0 {
                still += 1;
                continue;
            }
            worst = worst.max(found.verdict());
            _ = writeln!(lines, "{head} | {}{} | {found}", item.says(), if parts > 1 { format!(" part {part}") } else { String::new() });
        }
        if still == parts {
            _ = writeln!(lines, "{head} | {} | Same: nothing is written", item.says());
        }
    }
    _ = write!(lines, "{head} IN ALL {worst:?} | {}", case.said);
    let arguments = case.items.iter().find(|i| i.names == "arguments").map(|i| {
        let word = |n: usize| copies[0].get(i.at as usize + 4 * n..i.at as usize + 4 * n + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        [0, 1, 2].map(word)
    });
    if let Some(n) = arguments {
        _ = write!(lines, " by the card's numbers {n:?}");
    }
    let keeps = {
        let mut turns = locked(&TURNS);
        let t = turns.entry((case.hash, case.stage)).or_default();
        t.differs |= worst == Verdict::Different;
        let keeps = t.folders < FOLDERS && (case.whole || worst == Verdict::Different && t.folders == 0) && WRITTEN.load(Relaxed) < DISK;
        t.folders += u32::from(keeps);
        keeps
    };
    if keeps {
        let folder = format!("{:016x}-{number}", case.hash);
        _ = write!(lines, " KEPT in {folder}");
        kept(&wanted.folder.join(folder), case, copies, &lines)?;
    }
    say(wanted, &lines);
    Ok(())
}

/// Writes a case down: `case.txt` says what each file is.
fn kept(folder: &std::path::Path, case: &Case, copies: [&[u8]; 4], lines: &str) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", folder.display());
    std::fs::create_dir_all(folder).map_err(failed)?;
    let mut list = format!("{lines}\n");
    for (n, i) in case.items.iter().enumerate() {
        _ = writeln!(list, "ITEM {n} {} {}", if i.written { "written" } else { "read" }, i.says());
        for (part, (foot, rows, row)) in i.parts.iter().enumerate() {
            let f = &foot.Footprint;
            _ = writeln!(list, "  PART {part} format {} {}x{}x{} rows {rows} of {row} bytes", f.Format.0, f.Width, f.Height, f.Depth);
        }
        for (copy, name) in copies.iter().zip(["before", "title", "again", "ours"]).take(if i.written { 4 } else { 1 }) {
            let mut bytes: Vec<u8> = Vec::with_capacity(i.bytes as usize);
            if i.parts.is_empty() {
                bytes.extend(&copy[i.at as usize..(i.at + i.bytes) as usize]);
            } else {
                (0..i.parts.len()).for_each(|part| rows_of(i, part, copy, &mut bytes));
            }
            WRITTEN.fetch_add(bytes.len() as u64, Relaxed);
            std::fs::write(folder.join(format!("{n}-{name}.bin")), bytes).map_err(failed)?;
        }
    }
    std::fs::write(folder.join("case.txt"), list).map_err(failed)
}

fn rows_of(item: &Item, part: usize, copy: &[u8], to: &mut Vec<u8>) {
    rows(item, part, [copy; 4]).for_each(|(_, row)| to.extend(row[0]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::bindings::tests::{COMPUTE, Data, MESH, PIXEL, VERTEX};
    use crate::render::pack::{NATIVE, tests::pack};

    #[test]
    fn proving_all_requires_an_explicit_one() {
        for off in ["", " 0 ", "off", "false", "not a hash"] {
            assert_eq!(selection(off), None);
        }
        assert_eq!(selection(" 1 "), Some(vec![]));
        assert_eq!(selection("0000000000000011+0000000000000012"), Some(vec![0x11, 0x12]));
    }

    #[test]
    fn swap_beats_titles_but_its_reference_keeps_the_original_code_and_bindings() {
        let dir = std::env::temp_dir().join(format!("tequila-prove-swap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("0000000000000011.compute.dxil");
        // Opaque bytes of the same length, never submitted to the driver.
        let swap = b"the swapped program";
        let original = b"the initial program";
        std::fs::write(&file, swap).unwrap();
        let words = || Data::of(COMPUTE).written();
        let programs = [
            (0x11, 3, 0, words(), original.to_vec()),
            (0x11, 3, TITLES, words(), b"title".to_vec()),
            (0x12, 3, 0, words(), b"no other form".to_vec()),
            (0x13, 3, 0, words(), b"ordinary".to_vec()),
            (0x13, 3, TITLES, words(), b"title".to_vec()),
        ];
        let pack = pack("proof-swap", &programs).with_others(Some(dir.clone()));
        assert_eq!(references(&pack, &[]), BTreeMap::from([((0x11, Stage::Compute), PROVE_FIRST), ((0x13, Stage::Compute), TITLES)]));
        assert_eq!(references(&pack, &[0x11]), BTreeMap::from([((0x11, Stage::Compute), PROVE_FIRST)]));
        let active = pack.program(0x11, Stage::Compute).unwrap();
        let reference = pack.second(0x11, Stage::Compute, PROVE_FIRST).unwrap().unwrap();
        assert_eq!(&*active.code, swap);
        assert_eq!(&*reference.code, original);
        assert!(Arc::ptr_eq(&active.bindings, &reference.bindings));
        drop(active);
        std::fs::write(&file, original).unwrap();
        assert_eq!(references(&pack, &[0x11]), BTreeMap::from([((0x11, Stage::Compute), TITLES)]));
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn native_overrides_are_provable_without_titles_and_only_the_selected_stage_changes() {
        let entry = |hash, stage, kind| {
            [(hash, stage, 0, Data::of(kind).written(), b"original".to_vec()), (hash, stage, NATIVE, vec![], b"native".to_vec())]
        };
        let mut entries = [entry(1, 1, VERTEX), entry(2, 2, PIXEL), entry(3, 4, MESH), entry(4, 3, COMPUTE), entry(5, 0, PIXEL)].concat();
        entries.push((6, 3, 0, Data::of(COMPUTE).written(), b"identical".to_vec()));
        entries.push((6, 3, NATIVE, vec![], b"identical".to_vec()));
        let pack = pack("proof-native", &entries);
        let refs = references(&pack, &[]);
        assert_eq!(refs.len(), 4);
        for (hash, stage) in [(1, Stage::Vertex), (2, Stage::Pixel), (3, Stage::Mesh), (4, Stage::Compute)] {
            let form = refs[&(hash, stage)];
            let partner = if stage == Stage::Pixel { PROVE_FIRST } else { PROVE_PIXEL };
            assert_eq!(&*pack.second(hash, stage, form).unwrap().unwrap().code, b"original");
            assert_eq!(&*pack.second(hash, stage, partner).unwrap().unwrap().code, b"native");
            assert_eq!(&*pack.program(hash, stage).unwrap().code, b"native");
        }
        assert!(references(&pack, &[5, 6]).is_empty());
    }

    #[test]
    fn the_replacement_gets_its_whole_group_base_back() {
        for base in [0, PART, parts::PAIRED, parts::PAIRED | PART] {
            let (mut word, mut group) = (Some(17), base);
            let mut ours = Overrides::default();
            ours.swap(&mut word, &mut group);
            assert_eq!((word, group), (None, 0));
            ours.swap(&mut word, &mut group);
            assert_eq!((word, group), (Some(17), base));
        }
    }
}
