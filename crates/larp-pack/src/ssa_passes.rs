//! Passes that only make a translated program cheaper, over the DXIL that `larp-shader` writes: each can be left out, and the program
//! computes the same.
//!
//! The list, the names and the drivers are those of EngineHook's savings (`SavageCore/EngineHook`, `crates/enginehook-decompiler`,
//! `src/savings.rs`, `src/improve`, `src/write/dxil/lower`; GPL-3.0-or-later), which work on its own structured program. These here are
//! written anew for basic blocks and values in SSA form, as they stand in the bitcode, and do less where a proof needs what bitcode has lost.
//!
//! **They are on by default per the driver matrix** ([`Savings::of`]) unless `LARP_PACK_SSA_SAVINGS=0` (`off`, `none`) opts out
//! ([`Savings::parse`]), and then the pack has another recipe ([`Savings::fingerprint`]).
//!
//! What is read is written again without a change first, and has to be the same bytes; what comes out has to be sound (`Program::sound`). Where
//! either fails the program stays as it was.
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use larp_shader::emit::container_digest;
use larp_shader::{Container, FourCC};

use crate::Card;

/// The switch.
pub const SWITCH: &str = "LARP_PACK_SSA_SAVINGS";

/// One pass that may be left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saving {
    Again,
    Arms,
    Twins,
    OneLane,
    Neighbours,
    Opposites,
    Decided,
    Above,
    Repeats,
    Marks,
    SharedRays,
}

/// Whose compiler gets the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    Nvidia,
    /// AMD's own, for Windows.
    AmdWindows,
    /// Mesa's for AMD cards, under Wine or Proton.
    AmdRadv,
    /// Intel's, and any card that is of none of the others.
    IntelArc,
}

impl Driver {
    pub fn of(card: Card) -> Self {
        match card {
            Card { nvidia: true, .. } => Driver::Nvidia,
            Card { amd: true, wine: true, .. } => Driver::AmdRadv,
            Card { amd: true, .. } => Driver::AmdWindows,
            _ => Driver::IntelArc,
        }
    }
}

/// A row of the matrix: a pass, and with which drivers it is on when nothing else is said.
pub struct Row {
    pub saving: Saving,
    /// What the switch and the log call it; it stays.
    pub name: &'static str,
    pub on: &'static [Driver],
    pub what: &'static str,
}

const EVERY: &[Driver] = &[Driver::Nvidia, Driver::AmdWindows, Driver::AmdRadv, Driver::IntelArc];
/// Upstream has these two on everywhere, and has them do nothing but for this driver (`gathers_atomics`, `masks_same_number`).
const AMD_WINDOWS: &[Driver] = &[Driver::AmdWindows];
const RADV: &[Driver] = &[Driver::AmdRadv];

const fn row(saving: Saving, name: &'static str, on: &'static [Driver], what: &'static str) -> Row {
    Row { saving, name, on, what }
}

/// In the order of [`Saving`].
pub const ROWS: [Row; 11] = [
    row(Saving::Again, "again", EVERY, "a question asked again behind its answer is asked once"),
    row(Saving::Arms, "arms", EVERY, "what both arms of a question make alike is made once, in front of it"),
    row(Saving::Twins, "twins", EVERY, "what two arms end with alike stands once behind them"),
    row(Saving::OneLane, "one-lane", AMD_WINDOWS, "an atomic one lane does for its wave is not gathered a second time"),
    row(Saving::Neighbours, "neighbours", EVERY, "loads of words side by side are one load of up to four"),
    row(Saving::Opposites, "opposites", EVERY, "a negated compare is the opposite one"),
    row(Saving::Decided, "decided", EVERY, "a question the program has answered already goes"),
    row(Saving::Above, "above", EVERY, "a value several places make is made once, above them"),
    row(Saving::Repeats, "repeats", EVERY, "memory is not read again where the answer is still there"),
    row(Saving::Marks, "marks", AMD_WINDOWS, "a mask that the way to a descriptor loses anyway goes"),
    row(Saving::SharedRays, "shared-rays", RADV, "ray queries never in use together are one object"),
];

/// Which of them run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Savings(u32);

impl Savings {
    pub const NONE: Savings = Savings(0);
    pub const ALL: Savings = Savings((1 << ROWS.len()) - 1);

    /// The matrix's column for `driver`.
    pub fn of(driver: Driver) -> Savings {
        Savings(ROWS.iter().filter(|r| r.on.contains(&driver)).fold(0, |bits, r| bits | 1 << r.saving as u32))
    }

    pub const fn has(self, saving: Saving) -> bool {
        self.0 >> saving as u32 & 1 != 0
    }

    /// With the pass called `name` on or off. `None`: no pass has that name.
    pub fn with(self, name: &str, on: bool) -> Option<Savings> {
        let bit = 1 << ROWS.iter().find(|r| r.name == name)?.saving as u32;
        Some(Savings(if on { self.0 | bit } else { self.0 & !bit }))
    }

    /// What `said`, the value of [`SWITCH`], asks for with `driver`:
    ///
    /// * nothing, `0`, `off`, `none`: no pass;
    /// * `1`, `on`, `default`: the driver's own list ([`Savings::of`]);
    /// * `all`: every pass, whatever the driver;
    /// * names with commas between them: those alone;
    /// * names with `+` or `-` before them: the driver's own list with these on or off. Any of the words above may stand first, and the list
    ///   begins from that instead: `all,-marks`, `none,+repeats`.
    pub fn parse(said: &str, driver: Driver) -> Result<Savings, String> {
        let words: Vec<String> = said.split(',').map(|w| w.trim().to_ascii_lowercase()).filter(|w| !w.is_empty()).collect();
        let Some(first) = words.first() else { return Ok(Savings::NONE) };
        let (start, rest) = match first.as_str() {
            "0" | "off" | "none" => (Savings::NONE, &words[1..]),
            "1" | "on" | "default" => (Savings::of(driver), &words[1..]),
            "all" => (Savings::ALL, &words[1..]),
            _ if first.starts_with(['+', '-']) => (Savings::of(driver), &words[..]),
            _ => (Savings::NONE, &words[..]),
        };
        rest.iter().try_fold(start, |all, word| {
            let (name, on) = match word.strip_prefix('-') {
                Some(name) => (name, false),
                None => (word.strip_prefix('+').unwrap_or(word), true),
            };
            all.with(name, on).ok_or_else(|| {
                let names = ROWS.iter().map(|r| r.name).collect::<Vec<_>>().join(", ");
                format!("{SWITCH}: no pass is called {name:?}; there are {names}")
            })
        })
    }

    /// What the environment asks for. Unset defaults to the driver's verified matrix (`Savings::of(driver)`);
    /// set `LARP_PACK_SSA_SAVINGS=0`, `off`, or `none` to disable. What cannot be read asks for nothing, and is said once.
    pub fn of_environment(driver: Driver) -> Savings {
        static SAID: std::sync::Once = std::sync::Once::new();
        let Some(said) = std::env::var_os(SWITCH) else { return Savings::of(driver) };
        Savings::parse(&said.to_string_lossy(), driver).unwrap_or_else(|why| {
            SAID.call_once(|| eprintln!("{why}. No pass runs."));
            Savings::NONE
        })
    }

    /// The names of those that run, in the order of [`ROWS`] however they were asked for.
    pub fn names(self) -> String {
        ROWS.iter().filter(|r| self.has(r.saving)).map(|r| r.name).collect::<Vec<_>>().join(",")
    }

    /// What a pack's recipe holds of them: which run and how they are written, and nothing where none does. (The driver follows from the card,
    /// which the recipe has.)
    pub fn fingerprint(self) -> Option<[u8; 32]> {
        (self != Savings::NONE).then(|| {
            let mut all = blake3::Hasher::new();
            // (By lines: how a checkout ends them is nothing to the passes.)
            for line in ["ssa savings 1", &self.names()].into_iter().chain(include_str!("ssa_passes.rs").lines()) {
                all.update(line.as_bytes()).update(b"
");
            }
            *all.finalize().as_bytes()
        })
    }

    /// What the files of a pack that is being made have behind their names, so that one with other passes does not go on from them.
    pub(crate) fn suffix(self) -> String {
        self.fingerprint().map_or_else(String::new, |f| format!("+ssa-{:08x}", u32::from_be_bytes([f[0], f[1], f[2], f[3]])))
    }
}

/// The choice for the card the process makes programs for.
static CHOSEN: AtomicU32 = AtomicU32::new(0);

/// Reads the environment for `card`; [`saved`] does what it says from now on.
pub(crate) fn choose(card: Card) {
    CHOSEN.store(Savings::of_environment(Driver::of(card)).0, Relaxed);
}

/// A translated program with the passes of the process, or as it is where none runs or none finds anything.
pub(crate) fn saved(code: Vec<u8>) -> Vec<u8> {
    let savings = Savings(CHOSEN.load(Relaxed));
    if savings == Savings::NONE {
        return code;
    }
    let made = std::panic::catch_unwind(|| optimise(&code, savings)).ok().flatten();
    let mut total = TOTAL.lock().unwrap_or_else(|e| e.into_inner());
    total.seen += 1;
    match made {
        Some((better, report)) => {
            total.add(&report);
            better
        }
        None => code,
    }
}

static TOTAL: Mutex<Report> = Mutex::new(Report::NOTHING);

/// What [`saved`] has done since this was asked last. `None`: it saw no program.
pub(crate) fn take_total() -> Option<Report> {
    let total = std::mem::replace(&mut *TOTAL.lock().unwrap_or_else(|e| e.into_inner()), Report::NOTHING);
    (total.seen > 0).then_some(total)
}

/// What stands in a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    pub instructions: u64,
    pub blocks: u64,
    /// Branches on a condition.
    pub branches: u64,
    /// Reads of buffers, constants and textures that take no derivative.
    pub loads: u64,
    /// Of these, the raw ones, and the words they ask for.
    pub raw_loads: u64,
    pub raw_words: u64,
}

impl Metrics {
    const NOTHING: Metrics = Metrics { instructions: 0, blocks: 0, branches: 0, loads: 0, raw_loads: 0, raw_words: 0 };

    fn each(&self) -> [u64; 6] {
        [self.instructions, self.blocks, self.branches, self.loads, self.raw_loads, self.raw_words]
    }

    fn add(&mut self, o: &Metrics) {
        self.instructions += o.instructions;
        self.blocks += o.blocks;
        self.branches += o.branches;
        self.loads += o.loads;
        self.raw_loads += o.raw_loads;
        self.raw_words += o.raw_words;
    }

    /// Words a raw load brings on average.
    pub fn words_a_load(&self) -> f64 {
        self.raw_words as f64 / self.raw_loads.max(1) as f64
    }
}

/// What the passes did to one program, or to many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Programs looked at, and of these the changed ones, which alone are counted below.
    pub seen: u64,
    pub changed: u64,
    pub before: Metrics,
    pub after: Metrics,
    /// How often each pass found something, in the order of [`ROWS`].
    pub hits: [u64; ROWS.len()],
}

impl Report {
    pub const NOTHING: Report = Report { seen: 0, changed: 0, before: Metrics::NOTHING, after: Metrics::NOTHING, hits: [0; ROWS.len()] };

    /// Adds what was done to changed programs. (`seen` is the caller's to count.)
    pub fn add(&mut self, o: &Report) {
        self.changed += o.changed;
        self.before.add(&o.before);
        self.after.add(&o.after);
        self.hits.iter_mut().zip(o.hits).for_each(|(a, b)| *a += b);
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} of {} programs changed", self.changed, self.seen)?;
        let names = ["instructions", "blocks", "branches", "loads", "raw loads", "raw words"];
        for ((name, before), after) in names.iter().zip(self.before.each()).zip(self.after.each()) {
            let part = 100.0 * (after as f64 - before as f64) / before.max(1) as f64;
            write!(f, "; {name} {before} -> {after} ({part:+.2} %)")?;
        }
        write!(f, "; words a raw load {:.2} -> {:.2}", self.before.words_a_load(), self.after.words_a_load())?;
        ROWS.iter().zip(self.hits).filter(|(_, n)| *n > 0).try_for_each(|(r, n)| write!(f, "; {} {n}", r.name))
    }
}

/// What stands in the program of a container. `None`: it is not of `larp-shader`'s form.
pub fn metrics(container: &[u8]) -> Option<Metrics> {
    Some(Read::of(container)?.program.metrics())
}

/// The container with the passes of `savings` over its program, and what they did. `None`: they found nothing, or the program is not, byte for
/// byte, of the form `larp-shader` writes.
pub fn optimise(container: &[u8], savings: Savings) -> Option<(Vec<u8>, Report)> {
    if savings == Savings::NONE {
        return None;
    }
    let mut read = Read::of(container)?;
    let before = read.program.metrics();
    let hits = read.program.run(savings)?;
    let after = read.program.metrics();
    let out = read.written()?;
    Some((out, Report { seen: 1, changed: 1, before, after, hits }))
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// Bitcode. (`ballots.rs` has a reader of its own, which is in the recipe of AMD's packs: a change there would have all of them made again.)

const MODULE: u64 = 8;
const CONSTANTS: u64 = 11;
const FUNCTION: u64 = 12;
const SYMBOLS: u64 = 14;
const TYPES: u64 = 17;
/// Blocks a module nests at most. (What `larp-shader` writes has three.)
const DEEPEST: u32 = 16;

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Block { id: u64, abbrev: u32, items: Vec<Item> },
    Record { code: u64, ops: Vec<u64> },
}

fn signed(v: u64) -> i64 {
    // LLVM's sign-rotated integer encoding reserves negative zero for the minimum i64.
    match v {
        1 => i64::MIN,
        _ if v & 1 == 0 => (v >> 1) as i64,
        _ => -((v >> 1) as i64),
    }
}

fn unsigned(v: i64) -> u64 {
    if v >= 0 { (v as u64) << 1 } else { v.unsigned_abs() << 1 | 1 }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.at)
    }

    /// The next `n` bits, 32 at the most.
    fn take(&mut self, n: u32) -> Option<u64> {
        if n as usize > self.left() {
            return None;
        }
        let mut word = [0; 8];
        let from = &self.data[self.at / 8..];
        let len = from.len().min(8);
        word[..len].copy_from_slice(&from[..len]);
        let out = (u64::from_le_bytes(word) >> (self.at % 8)) & ((1 << n) - 1);
        self.at += n as usize;
        Some(out)
    }

    fn vbr(&mut self, width: u32) -> Option<u64> {
        let (mut out, mut shift, more) = (0, 0, 1 << (width - 1));
        while shift < 64 {
            let chunk = self.take(width)?;
            out |= (chunk & (more - 1)) << shift;
            if chunk & more == 0 {
                return Some(out);
            }
            shift += width - 1;
        }
        None
    }

    fn block(&mut self, depth: u32) -> Option<Item> {
        if depth >= DEEPEST {
            return None;
        }
        let id = self.vbr(8)?;
        let abbrev = u32::try_from(self.vbr(4)?).ok().filter(|a| (2..=32).contains(a))?;
        self.at = self.at.next_multiple_of(32);
        let words = self.take(32)? as usize;
        let end = self.at.checked_add(words.checked_mul(32)?)?;
        let mut items = Vec::new();
        loop {
            match self.take(abbrev)? {
                0 => {
                    self.at = self.at.next_multiple_of(32);
                    return (self.at == end).then_some(Item::Block { id, abbrev, items });
                }
                1 => items.push(self.block(depth + 1)?),
                3 => {
                    let code = self.vbr(6)?;
                    // (Each takes six bits at least.)
                    let count = usize::try_from(self.vbr(6)?).ok().filter(|&n| n <= self.left() / 6)?;
                    let ops = (0..count).map(|_| self.vbr(6)).collect::<Option<_>>()?;
                    items.push(Item::Record { code, ops });
                }
                // `larp-shader` writes no abbreviations; the compiler does.
                _ => return None,
            }
        }
    }
}

const MAGIC: &[u8] = b"BC\xC0\xDE";

fn parsed(bitcode: &[u8]) -> Option<Vec<Item>> {
    let mut bits = Bits { data: bitcode.strip_prefix(MAGIC)?, at: 0 };
    let mut top = Vec::new();
    while bits.left() > 0 {
        if bits.take(2)? != 1 {
            return None;
        }
        top.push(bits.block(0)?);
    }
    Some(top)
}

#[derive(Default)]
struct Out {
    words: Vec<u32>,
    now: u64,
    bits: u32,
}

impl Out {
    /// `n` is 32 at the most.
    fn put(&mut self, v: u64, n: u32) {
        self.now |= v << self.bits;
        self.bits += n;
        if self.bits >= 32 {
            self.words.push(self.now as u32);
            self.now >>= 32;
            self.bits -= 32;
        }
    }

    fn vbr(&mut self, mut v: u64, width: u32) {
        let more = 1 << (width - 1);
        while v >= more {
            self.put(v & (more - 1) | more, width);
            v >>= width - 1;
        }
        self.put(v, width);
    }

    fn align(&mut self) {
        if self.bits > 0 {
            self.words.push(self.now as u32);
            (self.now, self.bits) = (0, 0);
        }
    }

    fn item(&mut self, item: &Item, around: u32) {
        match item {
            Item::Block { id, abbrev, items } => {
                self.put(1, around);
                self.vbr(*id, 8);
                self.vbr(u64::from(*abbrev), 4);
                self.align();
                let at = self.words.len();
                self.words.push(0);
                items.iter().for_each(|i| self.item(i, *abbrev));
                self.put(0, *abbrev);
                self.align();
                self.words[at] = (self.words.len() - at - 1) as u32;
            }
            Item::Record { code, ops } => {
                self.put(3, around);
                self.vbr(*code, 6);
                self.vbr(ops.len() as u64, 6);
                ops.iter().for_each(|&op| self.vbr(op, 6));
            }
        }
    }
}

fn written(top: &[Item]) -> Vec<u8> {
    let mut out = Out::default();
    top.iter().for_each(|i| out.item(i, 2));
    out.align();
    MAGIC.iter().copied().chain(out.words.iter().flat_map(|w| w.to_le_bytes())).collect()
}

/// The container `of` with another `DXIL` part: `head`, which is all before the bitcode, and `bitcode`.
fn container_with(of: &Container<'_>, head: &[u8], bitcode: &[u8]) -> Vec<u8> {
    let mut dxil = [head, bitcode].concat();
    dxil.resize(dxil.len().next_multiple_of(4), 0);
    let dwords = (dxil.len() / 4) as u32;
    dxil[4..8].copy_from_slice(&dwords.to_le_bytes());
    dxil[20..24].copy_from_slice(&(bitcode.len() as u32).to_le_bytes());
    let parts: Vec<_> = of.parts.iter().map(|p| (p.fourcc.0, if p.fourcc == FourCC::DXIL { &dxil[..] } else { p.data })).collect();
    let first = 32 + 4 * parts.len();
    let total = first + parts.iter().map(|p| 8 + p.1.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend(b"DXBC");
    out.extend([0; 16]);
    [1, total as u32, parts.len() as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
    let mut at = first;
    for (_, data) in &parts {
        out.extend((at as u32).to_le_bytes());
        at += 8 + data.len();
    }
    for (name, data) in &parts {
        out.extend(name);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(*data);
    }
    let digest = container_digest(&out);
    out[4..20].copy_from_slice(&digest);
    out
}

/// A container that was read, with its program and the way back.
struct Read<'c> {
    container: Container<'c>,
    head: &'c [u8],
    top: Vec<Item>,
    /// Where the module stands in `top`, and in it its constants and its one function.
    at: [usize; 3],
    program: Program,
}

impl<'c> Read<'c> {
    fn of(bytes: &'c [u8]) -> Option<Self> {
        let container = Container::parse(bytes).ok()?;
        let dxil = container.part(FourCC::DXIL)?.data;
        let word = |at: usize| Some(u32::from_le_bytes(*dxil.get(at..)?.first_chunk()?) as usize);
        if dxil.get(8..12)? != b"DXIL" {
            return None;
        }
        let start = 8usize.checked_add(word(16)?)?;
        let bitcode = dxil.get(start..start.checked_add(word(20)?)?)?;
        let head = dxil.get(..start).filter(|h| h.len() >= 24)?;
        // (A digest of the program would be another one now. `larp-shader` leaves it at nought.)
        if container.part(FourCC::HASH).is_some_and(|p| p.data.iter().any(|&b| b != 0)) {
            return None;
        }
        let top = parsed(bitcode)?;
        let (at, program) = Program::of(&top)?;
        let read = Self { container, head, top, at, program };
        // What is not understood does not come out as it was.
        (read.written()? == bytes).then_some(read)
    }

    fn written(&self) -> Option<Vec<u8>> {
        let (constants, function) = self.program.items()?;
        let mut top = self.top.clone();
        let Item::Block { items, .. } = &mut top[self.at[0]] else { return None };
        if let Item::Block { items, .. } = &mut items[self.at[1]] {
            items.extend(constants);
        }
        if let Item::Block { items, .. } = &mut items[self.at[2]] {
            *items = function;
        }
        Some(container_with(&self.container, self.head, &written(&top)))
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The program

/// The number of a value: below `Program::base` of a global or a constant of the module, else of an instruction or a constant put in here.
type Value = u32;

/// The instructions of LLVM 3.7's bitcode that `larp-shader` writes, by their records.
mod code {
    pub const BIN: u8 = 2;
    pub const CAST: u8 = 3;
    pub const RET: u8 = 10;
    pub const BR: u8 = 11;
    pub const PHI: u8 = 16;
    pub const LOAD: u8 = 20;
    pub const EXTRACT: u8 = 26;
    pub const CMP: u8 = 28;
    pub const SELECT: u8 = 29;
    pub const CALL: u8 = 34;
    pub const RMW: u8 = 38;
    pub const GEP: u8 = 43;
    pub const STORE: u8 = 44;
    pub const SWAP: u8 = 46;
}

/// `BIN`'s operators.
mod bin {
    pub const ADD: u64 = 0;
    pub const SUB: u64 = 1;
    pub const UDIV: u64 = 3;
    pub const SDIV: u64 = 4;
    pub const UREM: u64 = 5;
    pub const SREM: u64 = 6;
    pub const SHL: u64 = 7;
    pub const LSHR: u64 = 8;
    pub const AND: u64 = 10;
    pub const OR: u64 = 11;
    pub const XOR: u64 = 12;
}

/// The operations of DXIL the passes know by name.
mod dx {
    pub const LOAD_INPUT: u32 = 4;
    pub const STORE_OUTPUT: u32 = 5;
    pub const UMAX: u32 = 39;
    pub const UMIN: u32 = 40;
    pub const UBFE: u32 = 52;
    pub const CBUFFER_LOAD: u32 = 59;
    pub const SAMPLE_LEVEL: u32 = 62;
    pub const TEXTURE_LOAD: u32 = 66;
    pub const TEXTURE_STORE: u32 = 67;
    pub const BUFFER_LOAD: u32 = 68;
    pub const BUFFER_STORE: u32 = 69;
    pub const DIMENSIONS: u32 = 72;
    pub const ATOMIC: u32 = 78;
    pub const ATOMIC_SWAP: u32 = 79;
    pub const GROUP_ID: u32 = 94;
    pub const IS_FIRST_LANE: u32 = 110;
    pub const LANE_INDEX: u32 = 111;
    pub const FIRST_LANE: u32 = 118;
    pub const RAW_LOAD: u32 = 139;
    pub const RAW_STORE: u32 = 140;
    pub const NEW_QUERY: u32 = 178;
    pub const TRACE: u32 = 179;
    pub const LAST_OF_QUERY: u32 = 215;
    pub const ANNOTATE: u32 = 216;
    pub const HEAP_HANDLE: u32 = 218;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Inst {
    id: Option<Value>,
    code: u8,
    /// The values it takes; of a call the function comes first, and then the number of the operation.
    args: Vec<Value>,
    /// All else in its record: types, operators, flags, and blocks. (Of a phi: its type, then a block for each value.)
    imm: Vec<u64>,
}

/// Instructions with the same key make the same value of the same operands.
type Key = (u8, Vec<Value>, Vec<u64>);

impl Inst {
    fn key(&self) -> Key {
        (self.code, self.args.clone(), self.imm.clone())
    }

    fn is_phi(&self) -> bool {
        self.code == code::PHI
    }

    /// What a phi is when control comes from `block`.
    fn on(&self, block: usize) -> Option<Value> {
        self.imm[1..].iter().position(|&l| l == block as u64).map(|n| self.args[n])
    }
}

/// How far an instruction may go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Computes; may stand anywhere its operands are.
    Alu,
    /// The same for all time in one lane, but not to be asked by other lanes than it was: a view named by a number that is one for the lanes here.
    Fixed,
    /// Reads memory, through the view in `args[2]`.
    Read,
    Other,
}

#[derive(Clone, PartialEq, Eq)]
enum Ty {
    Int(u32),
    Void,
    Struct(Vec<u64>),
    /// With the type it returns.
    Function(u64),
    Else,
}

/// What a module says of the values below its function.
#[derive(Clone, Default)]
struct Names {
    types: Vec<Ty>,
    /// Integers: their width, and the value in that.
    ints: HashMap<Value, (u32, u64)>,
    sets: HashMap<Value, Vec<Value>>,
    undefined: HashSet<Value>,
    /// The functions.
    called: HashMap<Value, String>,
}

#[derive(Clone)]
struct Program {
    names: Names,
    base: Value,
    /// The next number nobody has.
    next: Value,
    /// Constants put in here: their type, and the record's value.
    added: Vec<(Value, u64, i64)>,
    blocks: Vec<Vec<Inst>>,
}

/// Instructions between two places that share a value at the most: over a longer way it costs more in registers than it saves. (EngineHook's
/// `FAR`.)
const FAR: usize = 200;
/// Values one pass brings up in one round.
const RAISED: u64 = 16;
/// Times the passes are gone through.
const ROUNDS: usize = 4;
/// How deep what a number is made of is looked at.
const DEEP: u32 = 8;

impl Program {
    fn of(top: &[Item]) -> Option<([usize; 3], Self)> {
        let module = top.iter().position(|i| matches!(i, Item::Block { id: MODULE, .. }))?;
        let Item::Block { items: all, .. } = &top[module] else { return None };
        let only = |which: u64| {
            let mut at = all.iter().enumerate().filter(|(_, i)| matches!(i, Item::Block { id, .. } if *id == which)).map(|i| i.0);
            at.next().filter(|_| at.next().is_none())
        };
        let (constants, function) = (only(CONSTANTS)?, only(FUNCTION)?);
        let (mut names, mut next) = (Names::default(), 0);
        for item in all {
            match item {
                Item::Block { id: TYPES, items, .. } => names.read_types(items)?,
                // (A global, a function, an alias: each has a number, and the constants come behind them.)
                Item::Record { code: 7 | 8 | 9 | 14, .. } => next += 1,
                _ => {}
            }
        }
        let Item::Block { items, .. } = &all[constants] else { return None };
        names.read_constants(items, &mut next)?;
        for item in all {
            let Item::Block { id: SYMBOLS, items, .. } = item else { continue };
            for item in items {
                let Item::Record { code: 1, ops } = item else { return None };
                let (value, name) = ops.split_first()?;
                names.called.insert(Value::try_from(*value).ok()?, name.iter().map(|&b| b as u8 as char).collect());
            }
        }
        let Item::Block { items, .. } = &all[function] else { return None };
        let mut program = Self { names, base: next, next, added: Vec::new(), blocks: Vec::new() };
        program.read(items)?;
        Some(([module, constants, function], program))
    }

    fn read(&mut self, items: &[Item]) -> Option<()> {
        let (Item::Record { code: 1, ops }, lines) = items.split_first()? else { return None };
        let count = *ops.first()?;
        let mut block = Vec::new();
        for line in lines {
            let Item::Record { code, ops } = line else { return None };
            let inst = self.inst(u8::try_from(*code).ok()?, ops)?;
            let ends = matches!(inst.code, code::BR | code::RET);
            block.push(inst);
            if ends {
                self.blocks.push(std::mem::take(&mut block));
            }
        }
        let labels = self.blocks.iter().flatten().filter(|i| i.code == code::BR).all(|i| i.imm.iter().all(|&b| b < count));
        // (A block none comes to is not what the translator writes.)
        (block.is_empty() && labels && self.blocks.len() as u64 == count && Flow::of(self).all_reached()).then_some(())
    }

    fn inst(&mut self, code: u8, ops: &[u64]) -> Option<Inst> {
        let now = self.next;
        let value = |back: u64| now.checked_sub(Value::try_from(back).ok()?);
        let values = |of: &[u64]| of.iter().map(|&v| value(v)).collect::<Option<Vec<_>>>();
        // How many of the numbers in front are values. The rest stands for itself.
        let front = |n: usize| {
            let (of, rest) = ops.split_at_checked(n)?;
            Some((values(of)?, rest.to_vec()))
        };
        let (args, imm) = match code {
            code::BIN | code::CMP => front(2).filter(|f| !f.1.is_empty())?,
            code::RMW | code::STORE => front(2)?,
            code::CAST => front(1).filter(|f| f.1.len() >= 2)?,
            code::LOAD | code::EXTRACT => front(1).filter(|f| !f.1.is_empty())?,
            code::SELECT | code::SWAP => front(3)?,
            code::RET => front(0).filter(|f| f.1.is_empty())?,
            code::BR => match ops {
                [to] => (vec![], vec![*to]),
                [yes, no, on] if yes != no => (vec![value(*on)?], vec![*yes, *no]),
                _ => return None,
            },
            code::PHI => {
                let (ty, pairs) = ops.split_first()?;
                let (mut args, mut imm) = (vec![], vec![*ty]);
                for pair in pairs.chunks(2) {
                    let &[back, from] = pair else { return None };
                    args.push(Value::try_from(i64::from(now).checked_sub(signed(back))?).ok()?);
                    imm.push(from);
                }
                (args, imm)
            }
            code::CALL => {
                let (front, of) = ops.split_at_checked(3).filter(|o| !o.1.is_empty())?;
                // (The function's type is said.)
                (front[1] >> 15 & 1 == 1).then_some(())?;
                (values(of)?, front.to_vec())
            }
            code::GEP => {
                let (front, of) = ops.split_at_checked(2)?;
                (values(of)?, front.to_vec())
            }
            _ => return None,
        };
        let silent = match code {
            code::RET | code::BR | code::STORE => true,
            code::CALL => *self.returns(imm[2])? == Ty::Void,
            _ => false,
        };
        let id = (!silent).then(|| self.fresh());
        Some(Inst { id, code, args, imm })
    }

    fn fresh(&mut self) -> Value {
        self.next += 1;
        self.next - 1
    }

    /// The records of the constants put in, and the function's.
    fn items(&self) -> Option<(Vec<Item>, Vec<Item>)> {
        let made = self.added.iter().map(|a| a.0).chain(self.blocks.iter().flatten().filter_map(|i| i.id));
        let number: HashMap<Value, Value> = made.zip(self.base..).collect();
        let number = |v: Value| if v < self.base { Some(v) } else { number.get(&v).copied() };
        let record = |code: u8, ops: Vec<u64>| Item::Record { code: code.into(), ops };
        let constants = self.added.iter().flat_map(|&(_, ty, v)| [record(1, vec![ty]), record(4, vec![unsigned(v)])]).collect();
        let mut out = vec![record(1, vec![self.blocks.len() as u64])];
        let mut now = self.base + self.added.len() as Value;
        for i in self.blocks.iter().flatten() {
            let back = |v: &Value| now.checked_sub(number(*v)?).filter(|&d| d > 0).map(u64::from);
            let ops = if i.is_phi() {
                let pairs = i.args.iter().zip(&i.imm[1..]).map(|(&v, &from)| Some([unsigned(i64::from(now) - i64::from(number(v)?)), from]));
                let pairs: Vec<_> = pairs.collect::<Option<_>>()?;
                [&i.imm[..1], &pairs.concat()].concat()
            } else {
                let values: Vec<u64> = i.args.iter().map(back).collect::<Option<_>>()?;
                // (Of these the values come last.)
                if matches!(i.code, code::CALL | code::GEP | code::BR) { [&i.imm[..], &values].concat() } else { [&values[..], &i.imm].concat() }
            };
            out.push(record(i.code, ops));
            now += Value::from(i.id.is_some());
        }
        Some((constants, out))
    }

    // What is asked of values

    /// The value of an integer constant.
    fn int(&self, v: Value) -> Option<u64> {
        self.names.ints.get(&v).map(|i| i.1)
    }

    fn truth(&self, v: Value) -> Option<bool> {
        self.names.ints.get(&v).filter(|i| i.0 == 1).map(|i| i.1 != 0)
    }

    /// The type of what a function of type `ty` returns.
    fn returns(&self, ty: u64) -> Option<&Ty> {
        match self.names.types.get(ty as usize)? {
            Ty::Function(of) => self.names.types.get(*of as usize),
            _ => None,
        }
    }

    /// The constant `v` of `bits` bits. `None`: the module has no such type.
    fn constant(&mut self, bits: u32, v: u64) -> Option<Value> {
        let there = self.names.ints.iter().filter(|(_, i)| **i == (bits, v)).map(|i| *i.0).min();
        there.or_else(|| {
            let ty = self.names.types.iter().position(|t| *t == Ty::Int(bits))? as u64;
            let id = self.fresh();
            let up = 64 - bits;
            self.added.push((id, ty, (v << up) as i64 >> up));
            self.names.ints.insert(id, (bits, v));
            Some(id)
        })
    }

    /// Which operation of DXIL an instruction is.
    fn op(&self, i: &Inst) -> Option<u32> {
        let (&f, rest) = i.args.split_first().filter(|_| i.code == code::CALL)?;
        self.names.called.get(&f).filter(|n| n.starts_with("dx.op."))?;
        self.int(*rest.first()?).map(|v| v as u32)
    }

    fn kind(&self, i: &Inst) -> Kind {
        match i.code {
            code::BIN | code::CAST | code::EXTRACT | code::CMP | code::SELECT | code::GEP => Kind::Alu,
            code::CALL => match self.op(i) {
                // Sums, roots, bits, halves. (43 divides.)
                Some(6..=42 | 44..=56 | 130 | 131) => Kind::Alu,
                // What a thread is, what it is handed, and views.
                Some(dx::LOAD_INPUT | 57 | 93..=96 | 160 | 216..=218) => Kind::Fixed,
                Some(dx::CBUFFER_LOAD | dx::SAMPLE_LEVEL | dx::TEXTURE_LOAD | dx::BUFFER_LOAD | dx::DIMENSIONS | dx::RAW_LOAD) => Kind::Read,
                _ => Kind::Other,
            },
            _ => Kind::Other,
        }
    }

    /// Whether it may go wrong where the program would not have run it.
    fn traps(i: &Inst) -> bool {
        i.code == code::BIN && matches!(i.imm[0], bin::UDIV | bin::SDIV | bin::UREM | bin::SREM)
    }

    /// Whether what a view showed may be something else behind `i`. A view for reading waits for a barrier; before one, no write is promised to it.
    fn changes(&self, i: &Inst, writable: bool) -> bool {
        // (The group's memory has no view.)
        if i.code != code::CALL || self.kind(i) != Kind::Other {
            return false;
        }
        match self.op(i) {
            // Outputs, samples, discards and derivatives, waves and quads, what a mesh hands on, and ray queries.
            Some(dx::STORE_OUTPUT | 43 | 60..=65 | 73 | 74 | 81..=86 | 110..=123 | 168..=172 | dx::NEW_QUERY..=dx::LAST_OF_QUERY | 221) => false,
            Some(dx::TEXTURE_STORE | dx::BUFFER_STORE | dx::RAW_STORE | dx::ATOMIC | dx::ATOMIC_SWAP) => writable,
            _ => true,
        }
    }

    /// Whether the program may write through the view `v`, as far as one can see.
    fn writable(&self, v: Value, defs: &Defs<'_>) -> bool {
        const IS_UAV: u64 = 1 << 12;
        let says = defs.op(self, v, dx::ANNOTATE).and_then(|i| self.names.sets.get(i.args.get(3)?)).and_then(|s| self.int(*s.first()?));
        says.is_none_or(|s| s & IS_UAV != 0)
    }

    /// The type of `v`, where it is easily seen.
    fn type_of(&self, v: Value, defs: &Defs<'_>, deep: u32) -> Option<Ty> {
        if let Some(&(bits, _)) = self.names.ints.get(&v) {
            return Some(Ty::Int(bits));
        }
        let i = defs.get(v).filter(|_| deep > 0)?;
        let named = |n: u64| self.names.types.get(n as usize).cloned();
        match i.code {
            code::BIN | code::SELECT => self.type_of(i.args[0], defs, deep - 1).or_else(|| self.type_of(i.args[1], defs, deep - 1)),
            code::CMP => Some(Ty::Int(1)),
            code::CAST | code::PHI | code::LOAD => named(i.imm[0]),
            code::CALL => self.returns(i.imm[2]).cloned(),
            code::EXTRACT => match self.type_of(i.args[0], defs, deep - 1)? {
                Ty::Struct(parts) => named(*parts.get(i.imm[0] as usize)?),
                _ => None,
            },
            _ => None,
        }
    }

    /// The most a number can be.
    fn most(&self, v: Value, defs: &Defs<'_>, deep: u32) -> u64 {
        const ANY: u64 = u32::MAX as u64;
        if let Some(n) = self.int(v) {
            return n;
        }
        if !matches!(self.type_of(v, defs, DEEP), Some(Ty::Int(..=32))) {
            return u64::MAX;
        }
        let Some(i) = defs.get(v).filter(|_| deep > 0) else { return ANY };
        let of = |v: Value| self.most(v, defs, deep - 1);
        let all_ones = |n: u64| if n == 0 { 0 } else { u64::MAX >> n.leading_zeros() };
        let most = match (i.code, self.op(i)) {
            (code::BIN, _) => {
                let (a, b) = (i.args[0], i.args[1]);
                match (i.imm[0], self.int(b)) {
                    (bin::AND, _) => of(a).min(of(b)),
                    (bin::OR | bin::XOR, _) => all_ones(of(a) | of(b)),
                    (bin::ADD, _) => of(a).saturating_add(of(b)),
                    (bin::LSHR, Some(by)) if by < 32 => of(a) >> by,
                    (bin::SHL, Some(by)) if by < 32 => of(a).min(ANY) << by,
                    (bin::UREM, Some(by)) if by > 0 => of(a).min(by - 1),
                    _ => ANY,
                }
            }
            (code::SELECT, _) => of(i.args[0]).max(of(i.args[1])),
            // (`zext`, of what is narrower.)
            (code::CAST, _) if i.imm[1] == 1 => match self.type_of(i.args[0], defs, DEEP) {
                Some(Ty::Int(bits @ ..32)) => (1 << bits) - 1,
                _ => ANY,
            },
            (_, Some(dx::UMIN)) => of(i.args[2]).min(of(i.args[3])),
            (_, Some(dx::UMAX)) => of(i.args[2]).max(of(i.args[3])),
            (_, Some(dx::UBFE)) => self.int(i.args[2]).filter(|w| (1..32).contains(w)).map_or(ANY, |w| (1 << w) - 1),
            _ => ANY,
        };
        // (One that may go round is anything.)
        most.min(ANY)
    }

    fn metrics(&self) -> Metrics {
        let mut m = Metrics { blocks: self.blocks.len() as u64, ..Metrics::NOTHING };
        for i in self.blocks.iter().flatten() {
            m.instructions += 1;
            m.branches += u64::from(i.code == code::BR && !i.args.is_empty());
            m.loads += u64::from(self.kind(i) == Kind::Read);
            if self.op(i) == Some(dx::RAW_LOAD) {
                m.raw_loads += 1;
                m.raw_words += i.args.get(5).and_then(|&v| self.int(v)).map_or(0, |mask| mask.count_ones().into());
            }
        }
        m
    }

    // What is done to them

    /// Puts other values in the place of some, everywhere.
    fn replace(&mut self, by: &HashMap<Value, Value>) {
        if !by.is_empty() {
            self.blocks.iter_mut().flatten().flat_map(|i| &mut i.args).for_each(|a| *a = last(by, *a));
        }
    }

    /// Takes the instructions that make these values out.
    fn take_out(&mut self, gone: impl Fn(Value) -> bool) {
        self.blocks.iter_mut().for_each(|lines| lines.retain(|i| !i.id.is_some_and(&gone)));
    }

    /// Puts an instruction at the end of a block, in front of where that leads.
    fn put_last(&mut self, b: usize, i: Inst) {
        let end = self.blocks[b].len() - 1;
        self.blocks[b].insert(end, i);
    }

    /// Takes the edge `from` -> `to` out of the phis there.
    fn forget_edge(&mut self, from: usize, to: usize) {
        for i in self.blocks[to].iter_mut().take_while(|i| i.is_phi()) {
            if let Some(n) = i.imm[1..].iter().position(|&b| b == from as u64) {
                i.imm.remove(n + 1);
                i.args.remove(n);
            }
        }
    }

    /// Takes out the blocks none comes to any more, and phis that are the same on every way in.
    fn tidy(&mut self) {
        let reached = Flow::of(self).reached;
        let gone: Vec<usize> = (0..self.blocks.len()).filter(|&b| !reached[b]).collect();
        for &b in &gone {
            self.successors(b).into_iter().for_each(|s| self.forget_edge(b, s));
        }
        let single = |i: &Inst| i.id.filter(|_| i.is_phi() && i.args.iter().all(|a| *a == i.args[0])).map(|id| (id, i.args[0]));
        let by: HashMap<Value, Value> = self.blocks.iter().flatten().filter_map(single).collect();
        self.take_out(|id| by.contains_key(&id));
        self.replace(&by);
        if gone.is_empty() {
            return;
        }
        let mut number = vec![0; self.blocks.len()];
        (0..self.blocks.len()).filter(|&b| reached[b]).enumerate().for_each(|(n, b)| number[b] = n as u64);
        let mut there = reached.iter();
        self.blocks.retain(|_| there.next() == Some(&true));
        for i in self.blocks.iter_mut().flatten() {
            let labels = match i.code {
                code::BR => &mut i.imm[..],
                code::PHI => &mut i.imm[1..],
                _ => continue,
            };
            labels.iter_mut().for_each(|l| *l = number[*l as usize]);
        }
    }

    /// The functions that are called.
    fn called(&self) -> HashSet<Value> {
        self.blocks.iter().flatten().filter(|i| i.code == code::CALL).map(|i| i.args[0]).collect()
    }

    /// Takes out what nobody asks for. What a stage is handed stays: its signature says it is read. And so does one call of each function, as the
    /// validator refuses a module with one it does not call.
    fn sweep(&mut self) {
        let may_go = |p: &Self, i: &Inst| i.is_phi() || p.kind(i) != Kind::Other && p.op(i) != Some(dx::LOAD_INPUT);
        let defs = Defs::of(self);
        let mut open: Vec<Value> = self.blocks.iter().flatten().filter(|i| !may_go(self, i)).flat_map(|i| i.args.iter().copied()).collect();
        let mut wanted: HashSet<Value> = HashSet::new();
        let mut calls = self.blocks.iter().flatten().filter(|i| i.code == code::CALL);
        loop {
            while let Some(v) = open.pop() {
                if wanted.insert(v)
                    && let Some(i) = defs.get(v)
                {
                    open.extend(&i.args);
                }
            }
            // (A function is wanted as soon as a call of it is.)
            match calls.find(|i| !wanted.contains(&i.args[0])) {
                Some(i) => open.extend(i.id),
                None => break,
            }
        }
        let gone: HashSet<Value> = self.blocks.iter().flatten().filter(|i| may_go(self, i)).filter_map(|i| i.id).filter(|id| !wanted.contains(id)).collect();
        self.take_out(|id| gone.contains(&id));
    }

    fn successors(&self, b: usize) -> Vec<usize> {
        self.blocks[b].last().filter(|i| i.code == code::BR).map_or_else(Vec::new, |i| i.imm.iter().map(|&b| b as usize).collect())
    }

    /// What a block asks at its end, and where it goes on a yes and on a no.
    fn question(&self, b: usize) -> Option<(Value, usize, usize)> {
        let end = self.blocks[b].last().filter(|i| i.code == code::BR)?;
        Some((*end.args.first()?, end.imm[0] as usize, end.imm[1] as usize))
    }

    /// Whether every value is made before it is used, on every way, and every phi has a value for each way in.
    fn sound(&self) -> bool {
        let flow = Flow::of(self);
        let mut made: HashMap<Value, (usize, usize)> = HashMap::new();
        for (b, lines) in self.blocks.iter().enumerate() {
            for (n, i) in lines.iter().enumerate() {
                if i.id.is_some_and(|id| made.insert(id, (b, n)).is_some()) || matches!(i.code, code::BR | code::RET) != (n + 1 == lines.len()) {
                    return false;
                }
            }
        }
        let there = |v: Value, b: usize, n: usize| match made.get(&v) {
            Some(&(at, line)) if at == b => line < n,
            Some(&(at, _)) => flow.dominates(at, b),
            None => v < self.base || self.names.ints.contains_key(&v),
        };
        let block = |(b, lines): (usize, &Vec<Inst>)| {
            let phis = lines.iter().take_while(|i| i.is_phi()).count();
            let mut before = flow.before[b].clone();
            before.sort_unstable();
            let whole = |i: &Inst| {
                let mut from: Vec<usize> = i.imm[1..].iter().map(|&b| b as usize).collect();
                let made = i.args.iter().zip(&from).all(|(&v, &p)| there(v, p, usize::MAX));
                from.sort_unstable();
                made && from == before
            };
            let line = |(n, i): (usize, &Inst)| if n < phis { whole(i) } else { !i.is_phi() && i.args.iter().all(|&v| there(v, b, n)) };
            !lines.is_empty() && lines.iter().enumerate().all(line)
        };
        flow.all_reached() && self.blocks.iter().enumerate().all(block)
    }

    /// Runs the passes of `savings`, and says how often each found something. `None`: none did, or what came of it is not sound.
    fn run(&mut self, savings: Savings) -> Option<[u64; ROWS.len()]> {
        type Pass = fn(&mut Program) -> u64;
        // In EngineHook's order. What the last three make is not to be looked at again.
        const OVER: [(Saving, Pass); 8] = [
            (Saving::Again, again),
            (Saving::Arms, arms),
            (Saving::Twins, twins),
            (Saving::Neighbours, neighbours),
            (Saving::Opposites, opposites),
            (Saving::Decided, decided),
            (Saving::Above, above),
            (Saving::Repeats, repeats),
        ];
        const LAST: [(Saving, Pass); 3] = [(Saving::OneLane, one_lane), (Saving::Marks, marks), (Saving::SharedRays, shared_rays)];
        let called = self.called();
        let mut hits = [0; ROWS.len()];
        let mut go = |p: &mut Self, passes: &[(Saving, Pass)]| {
            let mut found = 0;
            for &(saving, pass) in passes.iter().filter(|(s, _)| savings.has(*s)) {
                let n = pass(p);
                debug_assert!(n == 0 || p.sound(), "{saving:?}");
                hits[saving as usize] += n;
                found += n;
            }
            if found > 0 {
                p.tidy();
                p.sweep();
            }
            found > 0
        };
        for _ in 0..ROUNDS {
            if !go(self, &OVER) {
                break;
            }
        }
        go(self, &LAST);
        (hits.iter().any(|&n| n > 0) && self.sound() && self.called() == called).then_some(hits)
    }
}

/// What stands for `v` in the end.
fn last(by: &HashMap<Value, Value>, mut v: Value) -> Value {
    while let Some(&other) = by.get(&v) {
        v = other;
    }
    v
}

impl Names {
    fn read_types(&mut self, items: &[Item]) -> Option<()> {
        for item in items {
            let Item::Record { code, ops } = item else { return None };
            let ty = match *code {
                // (How many there are, and the name of the next.)
                1 | 19 => continue,
                2 => Ty::Void,
                7 => Ty::Int(u32::try_from(*ops.first()?).ok().filter(|b| (1..=64).contains(b))?),
                18 | 20 => Ty::Struct(ops.get(1..)?.to_vec()),
                21 => Ty::Function(*ops.get(1)?),
                _ => Ty::Else,
            };
            self.types.push(ty);
        }
        Some(())
    }

    fn read_constants(&mut self, items: &[Item], next: &mut Value) -> Option<()> {
        let mut bits = None;
        for item in items {
            let Item::Record { code, ops } = item else { return None };
            let mut int = |v: u64| bits.map(|bits: u32| self.ints.insert(*next, (bits, v & (u64::MAX >> (64 - bits)))));
            match *code {
                1 => {
                    bits = match self.types.get(*ops.first()? as usize)? {
                        Ty::Int(bits) => Some(*bits),
                        _ => None,
                    };
                    continue;
                }
                2 => drop(int(0)),
                3 => drop(self.undefined.insert(*next)),
                4 => drop(int(signed(*ops.first()?) as u64)),
                7 => drop(self.sets.insert(*next, ops.iter().map(|&v| v as Value).collect())),
                _ => {}
            }
            *next += 1;
        }
        Some(())
    }
}

/// Where the values of a program are made.
struct Defs<'p>(HashMap<Value, (usize, &'p Inst)>);

impl<'p> Defs<'p> {
    fn of(p: &'p Program) -> Self {
        Self(p.blocks.iter().enumerate().flat_map(|(b, lines)| lines.iter().filter_map(move |i| Some((i.id?, (b, i))))).collect())
    }

    fn get(&self, v: Value) -> Option<&'p Inst> {
        self.0.get(&v).map(|d| d.1)
    }

    fn block(&self, v: Value) -> Option<usize> {
        self.0.get(&v).map(|d| d.0)
    }

    /// The instruction that makes `v`, if it is that operation.
    fn op(&self, p: &Program, v: Value, op: u32) -> Option<&'p Inst> {
        self.get(v).filter(|i| p.op(i) == Some(op))
    }
}

/// How the blocks follow one another.
struct Flow {
    after: Vec<Vec<usize>>,
    before: Vec<Vec<usize>>,
    reached: Vec<bool>,
    /// Those that are reached, each behind all before it but for the ends of loops.
    order: Vec<usize>,
    /// The next block that every way to one goes through; the first has itself.
    above: Vec<usize>,
    /// When a walk down the tree of these comes to a block and when it leaves it.
    span: Vec<(usize, usize)>,
}

impl Flow {
    fn of(p: &Program) -> Self {
        let n = p.blocks.len();
        let after: Vec<Vec<usize>> = (0..n).map(|b| p.successors(b)).collect();
        let (mut reached, mut order, mut open) = (vec![false; n], Vec::with_capacity(n), vec![]);
        if n > 0 {
            reached[0] = true;
            open.push((0, 0));
        }
        while let Some((b, next)) = open.last_mut() {
            match after[*b].get(*next) {
                Some(&s) => {
                    *next += 1;
                    if !std::mem::replace(&mut reached[s], true) {
                        open.push((s, 0));
                    }
                }
                None => {
                    order.push(*b);
                    open.pop();
                }
            }
        }
        order.reverse();
        let mut before = vec![vec![]; n];
        order.iter().for_each(|&b| after[b].iter().for_each(|&s| before[s].push(b)));
        let mut place = vec![usize::MAX; n];
        order.iter().enumerate().for_each(|(n, &b)| place[b] = n);
        // (Cooper, Harvey and Kennedy's.)
        let mut above = vec![usize::MAX; n];
        if n > 0 {
            above[0] = 0;
        }
        let mut changed = true;
        while changed {
            changed = false;
            for &b in order.iter().skip(1) {
                let meet = |mut x: usize, mut y: usize| {
                    while x != y {
                        if place[x] > place[y] { x = above[x] } else { y = above[y] }
                    }
                    x
                };
                let new = before[b].iter().copied().filter(|&p| above[p] != usize::MAX).reduce(meet);
                if let Some(new) = new.filter(|&new| above[b] != new) {
                    above[b] = new;
                    changed = true;
                }
            }
        }
        let mut below = vec![vec![]; n];
        order.iter().skip(1).for_each(|&b| below[above[b]].push(b));
        let (mut span, mut time, mut open) = (vec![(usize::MAX, 0); n], 0, vec![]);
        if n > 0 {
            open.push((0, 0));
            span[0].0 = 0;
        }
        while let Some((b, next)) = open.last_mut() {
            if let Some(&s) = below[*b].get(*next) {
                *next += 1;
                time += 1;
                span[s].0 = time;
                open.push((s, 0));
            } else {
                span[*b].1 = time;
                open.pop();
            }
        }
        Self { after, before, reached, order, above, span }
    }

    fn all_reached(&self) -> bool {
        self.reached.iter().all(|&r| r)
    }

    /// Whether every way to `b` goes through `a`.
    fn dominates(&self, a: usize, b: usize) -> bool {
        self.span[b].0 != usize::MAX && self.span[a].0 <= self.span[b].0 && self.span[b].0 <= self.span[a].1
    }

    /// The nearest block above both.
    fn meeting(&self, mut a: usize, b: usize) -> usize {
        while !self.dominates(a, b) {
            a = self.above[a];
        }
        a
    }

    /// Whether control gets from `a` to `b`, by one edge at least and never through `not`.
    fn leads(&self, a: usize, b: usize, not: Option<usize>) -> bool {
        let (mut seen, mut open) = (vec![false; self.after.len()], vec![a]);
        while let Some(x) = open.pop() {
            for &s in &self.after[x] {
                if s == b {
                    return true;
                }
                if Some(s) != not && !std::mem::replace(&mut seen[s], true) {
                    open.push(s);
                }
            }
        }
        false
    }

    /// Whether `to` is the block behind an answer alone, none else leading there, and `b` stands in or behind it.
    fn under(&self, to: usize, b: usize) -> bool {
        self.before[to].len() == 1 && self.dominates(to, b)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The passes. Each says how often it found something.

/// `if (c) { a } else { b } if (c) { d } else { e }` is `if (c) { a d } else { b e }`.
///
/// What stands between the two goes in front of both, so there must be nothing of the first in it, and nothing with an effect.
fn again(p: &mut Program) -> u64 {
    let mut found = 0;
    while found < RAISED {
        let flow = Flow::of(p);
        let Some(twice) = flow.order.iter().find_map(|&m| Twice::at(p, &flow, m)) else { break };
        twice.joined(p);
        p.tidy();
        found += 1;
    }
    found
}

/// A question that was asked before, and what there is to change for its going.
struct Twice {
    /// Where it was asked first, and where again.
    first: usize,
    again: usize,
    /// The blocks that lead to `again` with a yes and with a no, each with where that goes from there.
    ways: [(usize, usize); 2],
    /// The phis of `again`, which go.
    phis: usize,
    /// Other values for operands: block, line, operand.
    changes: Vec<(usize, usize, usize, Value)>,
    /// Phis where the two ways meet.
    meets: Vec<(usize, Inst)>,
    next: Value,
}

impl Twice {
    fn at(p: &Program, flow: &Flow, m: usize) -> Option<Self> {
        let (c, yes2, no2) = p.question(m)?;
        let &[one, other] = &flow.before[m][..] else { return None };
        let b = flow.above[m];
        let (_, yes, no) = p.question(b).filter(|q| q.0 == c && b != m)?;
        // By which answer control comes from a block in front of `m`.
        let answer = |from: usize| match from {
            _ if from == b => Some(m == yes),
            _ if flow.under(yes, from) => Some(true),
            _ => flow.under(no, from).then_some(false),
        };
        let (from_yes, from_no) = match (answer(one)?, answer(other)?) {
            (true, false) => (one, other),
            (false, true) => (other, one),
            _ => return None,
        };
        let ways = [(from_yes, yes2), (from_no, no2)];
        // (A loop's own question is not one of these.)
        if ways.iter().any(|&(from, to)| flow.dominates(m, from) || to == m || flow.after[from].contains(&to)) {
            return None;
        }
        let lines = &p.blocks[m];
        let phis = lines.iter().take_while(|i| i.is_phi()).count();
        let of_phis: HashSet<Value> = lines[..phis].iter().filter_map(|i| i.id).collect();
        let goes_up = |i: &Inst| p.kind(i) == Kind::Alu && !Program::traps(i) && !i.args.iter().any(|a| of_phis.contains(a));
        if !lines[phis..lines.len() - 1].iter().all(goes_up) {
            return None;
        }
        // What each phi is on either way; and behind the second question, a phi of the same where the two ways meet.
        let was: HashMap<Value, (Value, Value, u64)> =
            lines[..phis].iter().map(|i| Some((i.id?, (i.on(from_yes)?, i.on(from_no)?, i.imm[0])))).collect::<Option<_>>()?;
        let side = |at: usize| if flow.under(yes2, at) { Some(true) } else { flow.under(no2, at).then_some(false) };
        let (mut meets, mut changes, mut next) = (vec![], vec![], p.next);
        for (at, lines) in p.blocks.iter().enumerate().filter(|b| b.0 != m) {
            for (n, i) in lines.iter().enumerate() {
                for (k, a) in i.args.iter().enumerate() {
                    let Some(&(on_yes, on_no, _)) = was.get(a) else { continue };
                    // (A phi asks at the end of the block it comes from.)
                    let place = if i.is_phi() { i.imm[k + 1] as usize } else { at };
                    let new = match if place == m { Some(at == yes2) } else { side(place) } {
                        Some(true) => on_yes,
                        Some(false) => on_no,
                        None => {
                            // The block right below `m` on the way down to there.
                            let mut meet = place;
                            while flow.above[meet] != m {
                                meet = Some(flow.above[meet]).filter(|&up| up != meet)?;
                            }
                            match meets.iter().find(|x: &&(usize, Value, Value)| (x.0, x.1) == (meet, *a)) {
                                Some(there) => there.2,
                                None => {
                                    meets.push((meet, *a, next));
                                    next += 1;
                                    next - 1
                                }
                            }
                        }
                    };
                    changes.push((at, n, k, new));
                }
            }
        }
        let phi = |&(meet, v, id): &(usize, Value, Value)| {
            let (on_yes, on_no, ty) = was[&v];
            let (mut args, mut imm) = (vec![], vec![ty]);
            for &from in &flow.before[meet] {
                let (value, from) = match side(from) {
                    _ if from == m && meet == yes2 => (on_yes, from_yes),
                    _ if from == m => (on_no, from_no),
                    _ if flow.dominates(meet, from) => (id, from),
                    Some(true) => (on_yes, from),
                    Some(false) => (on_no, from),
                    None => return None,
                };
                args.push(value);
                imm.push(from as u64);
            }
            Some((meet, Inst { id: Some(id), code: code::PHI, args, imm }))
        };
        let meets = meets.iter().map(phi).collect::<Option<_>>()?;
        Some(Self { first: b, again: m, ways, phis, changes, meets, next })
    }

    fn joined(self, p: &mut Program) {
        let m = self.again;
        for (at, n, k, new) in self.changes {
            p.blocks[at][n].args[k] = new;
        }
        p.next = self.next;
        let mut up = p.blocks[m].split_off(self.phis);
        up.pop();
        up.into_iter().for_each(|i| p.put_last(self.first, i));
        // (It leads nowhere now, and nothing leads to it.)
        p.blocks[m].push(Inst { id: None, code: code::RET, args: vec![], imm: vec![] });
        for (from, to) in self.ways {
            if let Some(end) = p.blocks[from].last_mut() {
                end.imm.iter_mut().filter(|l| **l == m as u64).for_each(|l| *l = to as u64);
            }
            for i in p.blocks[to].iter_mut().take_while(|i| i.is_phi()) {
                i.imm[1..].iter_mut().filter(|l| **l == m as u64).for_each(|l| *l = from as u64);
            }
        }
        self.meets.into_iter().for_each(|(meet, phi)| p.blocks[meet].insert(0, phi));
    }
}

/// What both arms of a question make, of values from before it, is made in front of it.
fn arms(p: &mut Program) -> u64 {
    let flow = Flow::of(p);
    let mut found = 0;
    for &b in &flow.order {
        let Some((_, yes, no)) = p.question(b) else { continue };
        if !flow.under(yes, yes) || !flow.under(no, no) {
            continue;
        }
        while let Some((m, n)) = same_in_both(p, yes, no) {
            let (one, other) = (p.blocks[yes].remove(m), p.blocks[no].remove(n));
            if let (Some(a), Some(b)) = (one.id, other.id) {
                p.replace(&HashMap::from([(b, a)]));
            }
            p.put_last(b, one);
            found += 1;
        }
    }
    found
}

fn same_in_both(p: &Program, yes: usize, no: usize) -> Option<(usize, usize)> {
    // (Most arms have nothing in common: that is seen without a look at the rest.)
    let codes = |arm: usize| p.blocks[arm].iter().take(FAR).filter(|i| matches!(p.kind(i), Kind::Alu | Kind::Read)).map(Inst::key).collect::<HashSet<Key>>();
    if codes(yes).is_disjoint(&codes(no)) {
        return None;
    }
    let defs = Defs::of(p);
    // What may go up out of an arm, and where it stands.
    let may = |arm: usize| -> Vec<(usize, &Inst)> {
        // Whether the memory is as it was before the arm, behind views that are for reading and those that are not.
        let mut still = [true; 2];
        let mut out = vec![];
        for (n, i) in p.blocks[arm].iter().enumerate().take(FAR) {
            let free = match p.kind(i) {
                Kind::Alu => true,
                Kind::Read => i.args.get(2).is_some_and(|&v| still[usize::from(p.writable(v, &defs))]),
                _ => false,
            };
            if free && i.args.iter().all(|&a| defs.block(a) != Some(arm)) {
                out.push((n, i));
            }
            still = [still[0] && !p.changes(i, false), still[1] && !p.changes(i, true)];
        }
        out
    };
    let there: HashMap<Key, usize> = may(no).into_iter().rev().map(|(n, i)| (i.key(), n)).collect();
    may(yes).into_iter().find_map(|(m, i)| Some((m, *there.get(&i.key())?)))
}

/// What two arms end with alike stands once behind them.
fn twins(p: &mut Program) -> u64 {
    let flow = Flow::of(p);
    let mut found = 0;
    for &m in &flow.order {
        let &[a, b] = &flow.before[m][..] else { continue };
        if flow.after[a].len() != 1 || flow.after[b].len() != 1 || flow.dominates(m, a) || flow.dominates(m, b) {
            continue;
        }
        while let Some((line, gone)) = same_end(p, m, a, b) {
            for b in [a, b] {
                let n = p.blocks[b].len() - 2;
                p.blocks[b].remove(n);
            }
            let phis = p.blocks[m].iter().take_while(|i| i.is_phi()).count();
            let id = line.id;
            p.blocks[m].insert(phis, line);
            p.take_out(|v| gone.contains(&v));
            if let Some(id) = id {
                p.replace(&gone.into_iter().map(|g| (g, id)).collect());
            }
            found += 1;
        }
    }
    found
}

/// The line that `a` and `b` both end with before they meet in `m`, as it stands there, and the phis of `m` that it makes needless.
fn same_end(p: &Program, m: usize, a: usize, b: usize) -> Option<(Inst, Vec<Value>)> {
    let before_end = |b: usize| p.blocks[b].len().checked_sub(2).map(|n| &p.blocks[b][n]);
    let (x, y) = (before_end(a)?, before_end(b)?);
    if x.code != y.code || x.imm != y.imm || x.args.len() != y.args.len() || x.is_phi() {
        return None;
    }
    let op = p.op(x);
    let writes = matches!(op, Some(dx::STORE_OUTPUT | dx::TEXTURE_STORE | dx::BUFFER_STORE | dx::RAW_STORE));
    if !(matches!(p.kind(x), Kind::Alu | Kind::Read) || writes || matches!(x.code, code::LOAD | code::STORE)) {
        return None;
    }
    // Which values the arms hand on together.
    let phis = p.blocks[m].iter().take_while(|i| i.is_phi());
    let pairs: Vec<_> = phis.map(|i| Some((i.id?, i.on(a)?, i.on(b)?))).collect::<Option<_>>()?;
    // (What an operation wants to be a constant is none any more as a phi.)
    let may_differ = |n: usize| match x.code {
        code::BIN | code::CMP | code::SELECT | code::CAST => true,
        code::CALL => p.kind(x) == Kind::Alu && n >= 2 || op == Some(dx::RAW_STORE) && (n == 3 || (5..9).contains(&n)),
        _ => false,
    };
    let mut line = x.clone();
    for (n, (&u, &v)) in x.args.iter().zip(&y.args).enumerate().filter(|(_, (u, v))| u != v) {
        line.args[n] = pairs.iter().find(|q| (q.1, q.2) == (u, v) && may_differ(n))?.0;
    }
    // A value of an arm is asked for in the arm, or by a phi here; and that has to be of both.
    let one = pairs.iter().all(|q| (Some(q.1) == x.id) == (Some(q.2) == y.id));
    one.then(|| (line, pairs.iter().filter(|q| Some(q.1) == x.id).map(|q| q.0).collect()))
}

/// A raw load of whole words.
#[derive(Clone, Copy)]
struct Raw {
    line: usize,
    id: Value,
    /// The view, and the function, which says what type the words are.
    of: (Value, Value),
    align: Value,
    /// The place: a value, if it is no constant, and bytes behind it.
    from: Option<Value>,
    bytes: u64,
    words: u64,
    place: Value,
}

impl Raw {
    fn of(p: &Program, defs: &Defs<'_>, line: usize, i: &Inst) -> Option<Self> {
        if p.op(i) != Some(dx::RAW_LOAD) {
            return None;
        }
        let &[f, _, view, place, inside, mask, align] = &i.args[..] else { return None };
        let words = p.int(mask).filter(|m| matches!(m, 1 | 3 | 7 | 15))?.count_ones().into();
        let typed = p.names.called.get(&f).is_some_and(|n| n.ends_with(".i32") || n.ends_with(".f32"));
        if !typed || !p.names.undefined.contains(&inside) {
            return None;
        }
        let (mut from, mut bytes) = (place, 0);
        for _ in 0..DEEP {
            let Some(add) = defs.get(from).filter(|i| i.code == code::BIN && i.imm[0] == bin::ADD) else { break };
            let (a, b) = (add.args[0], add.args[1]);
            match (p.int(a), p.int(b)) {
                (_, Some(n)) => (from, bytes) = (a, bytes + n),
                (Some(n), None) => (from, bytes) = (b, bytes + n),
                _ => break,
            }
        }
        let (from, bytes) = p.int(from).map_or((Some(from), bytes), |n| (None, bytes + n));
        Some(Self { line, id: i.id?, of: (view, f), align, from, bytes, words, place })
    }

    fn end(&self) -> u64 {
        self.bytes + 4 * self.words
    }
}

/// Loads of words side by side are one load.
///
/// The view answers 0 for each word past its end by itself, so a wider load has in each word what the narrow one had; but not where the
/// place goes round 2^32, so it must be known not to.
fn neighbours(p: &mut Program) -> u64 {
    let mut found = 0;
    for b in 0..p.blocks.len() {
        let mut done = HashSet::new();
        while let Some(group) = next_group(p, b, &mut done) {
            let first = group[0];
            let low = group.iter().fold(first, |low, r| if r.bytes < low.bytes { *r } else { low });
            let words = group.iter().map(|r| (r.end() - low.bytes) / 4).max().unwrap_or(1);
            let Some(mask) = p.constant(8, (1 << words) - 1) else { return found };
            let line = &mut p.blocks[b][first.line];
            (line.args[3], line.args[5]) = (low.place, mask);
            let parts: HashMap<Value, u64> = group.iter().map(|r| (r.id, (r.bytes - low.bytes) / 4)).collect();
            for i in p.blocks.iter_mut().flatten().filter(|i| i.code == code::EXTRACT) {
                if let Some(&by) = parts.get(&i.args[0]) {
                    i.args[0] = first.id;
                    i.imm[0] += by;
                }
            }
            p.take_out(|id| id != first.id && parts.contains_key(&id));
            found += group.len() as u64 - 1;
        }
    }
    found
}

/// The next loads in `b` that can be one, the first of them first; that is none of `done`, and is then.
fn next_group(p: &Program, b: usize, done: &mut HashSet<Value>) -> Option<Vec<Raw>> {
    let lines = &p.blocks[b];
    if lines.iter().filter(|i| p.op(i) == Some(dx::RAW_LOAD)).count() < 2 {
        return None;
    }
    let (defs, whole) = (Defs::of(p), whole_answers(p));
    let loads: Vec<Raw> = lines.iter().enumerate().filter_map(|(n, i)| Raw::of(p, &defs, n, i)).filter(|r| !whole.contains(&r.id)).collect();
    let place: HashMap<Value, usize> = lines.iter().enumerate().filter_map(|(n, i)| Some((i.id?, n))).collect();
    for (k, first) in loads.iter().enumerate() {
        if !done.insert(first.id) {
            continue;
        }
        let writable = p.writable(first.of.0, &defs);
        let most = first.from.map_or(0, |v| p.most(v, &defs, DEEP));
        let (mut group, mut low, mut high) = (vec![*first], first.bytes, first.end());
        // (Again and again: one may be the bridge to another.)
        while let Some(more) = loads[k + 1..].iter().find(|r| {
            (r.of, r.align, r.from) == (first.of, first.align, first.from)
                && !group.iter().any(|g| g.id == r.id)
                && r.line - first.line <= FAR
                && high.max(r.end()) - low.min(r.bytes) <= 16
                && (r.bytes <= high && r.end() >= low)
                && r.bytes.abs_diff(first.bytes) % 4 == 0
                // Its place is known where the first stands.
                && (r.bytes >= low || place.get(&r.place).is_none_or(|&n| n < first.line))
                && most.saturating_add(high.max(r.end())) <= u64::from(u32::MAX)
                && !lines[first.line..r.line].iter().any(|i| p.changes(i, writable))
        }) {
            (low, high) = (low.min(more.bytes), high.max(more.end()));
            group.push(*more);
        }
        if group.len() > 1 {
            return Some(group);
        }
    }
    None
}

/// The loads of which something else than single words is asked.
fn whole_answers(p: &Program) -> HashSet<Value> {
    p.blocks.iter().flatten().filter(|i| i.code != code::EXTRACT || i.imm[0] >= 4).flat_map(|i| i.args.iter().copied()).collect()
}

/// `!(a != b)` is `a == b`. Only opposites that answer the same for a NaN: an order of floats keeps its negation.
fn opposites(p: &mut Program) -> u64 {
    let defs = Defs::of(p);
    let turned = |i: &Inst| {
        let of = defs.get(negated(p, i)?).filter(|d| d.code == code::CMP && d.imm.len() == 1)?;
        Some(Inst { id: i.id, code: code::CMP, args: of.args.clone(), imm: vec![opposite(of.imm[0])?] })
    };
    let mut new: Vec<(usize, usize, Inst)> = vec![];
    for (b, lines) in p.blocks.iter().enumerate() {
        new.extend(lines.iter().enumerate().filter_map(|(n, i)| Some((b, n, turned(i)?))));
    }
    let found = new.len() as u64;
    new.into_iter().for_each(|(b, n, i)| p.blocks[b][n] = i);
    found
}

/// What `i` is the negation of.
fn negated(p: &Program, i: &Inst) -> Option<Value> {
    if i.code != code::BIN || i.imm[0] != bin::XOR {
        return None;
    }
    match (p.truth(i.args[0]), p.truth(i.args[1])) {
        (_, Some(true)) => Some(i.args[0]),
        (Some(true), _) => Some(i.args[1]),
        _ => None,
    }
}

fn opposite(how: u64) -> Option<u64> {
    Some(match how {
        // Floats: equal (and ordered), and not equal or unordered.
        1 => 14,
        14 => 1,
        // Integers: ==, !=; then >, >=, <, <= without a sign and with one.
        32 => 33,
        33 => 32,
        34 | 38 => how + 3,
        35 | 39 => how + 1,
        36 | 40 => how - 1,
        37 | 41 => how - 3,
        _ => return None,
    })
}

/// What a question was answered is known behind the answer, and some questions about numbers have one answer only.
///
/// A way out of a loop stays, whatever is known of it: a driver counts on it.
fn decided(p: &mut Program) -> u64 {
    let (Some(no), Some(yes)) = (p.constant(1, 0), p.constant(1, 1)) else { return 0 };
    let constant = |t: bool| if t { yes } else { no };
    let flow = Flow::of(p);
    let kept = exits(p, &flow);
    let found = replace_but(p, &answered(p, constant), &kept) + known_from_above(p, &flow, &kept, constant);
    if found == 0 {
        return 0;
    }
    // What follows from that.
    let mut by: HashMap<Value, Value> = HashMap::new();
    for i in flow.order.iter().flat_map(|&b| &p.blocks[b]) {
        let arg = |n: usize| last(&by, i.args[n]);
        let new = match i.code {
            code::SELECT => p.truth(arg(2)).map(|t| arg(usize::from(!t))),
            code::BIN => match (i.imm[0], p.truth(arg(0)), p.truth(arg(1))) {
                (bin::AND, Some(true), _) | (bin::OR, Some(false), _) => Some(arg(1)),
                (bin::AND, _, Some(true)) | (bin::OR, _, Some(false)) => Some(arg(0)),
                (bin::AND, Some(false), _) | (bin::AND, _, Some(false)) => Some(no),
                (bin::OR, Some(true), _) | (bin::OR, _, Some(true)) => Some(yes),
                (bin::XOR, Some(a), Some(b)) => Some(constant(a != b)),
                _ => None,
            },
            _ => None,
        };
        if let (Some(new), Some(id)) = (new, i.id) {
            by.insert(id, new);
        }
    }
    replace_but(p, &by, &kept);
    for b in 0..p.blocks.len() {
        let Some((c, yes, no)) = p.question(b) else { continue };
        let Some(t) = p.truth(c) else { continue };
        let (to, gone) = if t { (yes, no) } else { (no, yes) };
        if kept.contains(&b) || !can_lose(p, b, to) {
            continue;
        }
        if let Some(end) = p.blocks[b].last_mut() {
            (end.args, end.imm) = (vec![], vec![to as u64]);
        }
        p.forget_edge(b, gone);
    }
    p.tidy();
    found
}

/// Questions about numbers that have one answer, and limits that hold nothing back.
fn answered(p: &Program, constant: impl Fn(bool) -> Value) -> HashMap<Value, Value> {
    let defs = Defs::of(p);
    let most = |v: Value| p.most(v, &defs, DEEP);
    let new = |i: &Inst| match (i.code, p.op(i)) {
        (code::CMP, _) => answer(i.imm[0], [0, 1].map(|n| (p.int(i.args[n]).unwrap_or(0), most(i.args[n])))).map(&constant),
        (_, Some(dx::UMIN)) => match (p.int(i.args[2]), p.int(i.args[3])) {
            (None, Some(k)) if most(i.args[2]) <= k => Some(i.args[2]),
            (Some(k), None) if most(i.args[3]) <= k => Some(i.args[3]),
            _ => None,
        },
        _ => None,
    };
    p.blocks.iter().flatten().filter_map(|i| Some((i.id?, new(i)?))).collect()
}

/// The one answer of a compare of two numbers, each of which is from the first to the second of its two.
fn answer(how: u64, [a, b]: [(u64, u64); 2]) -> Option<bool> {
    let under = |a: (u64, u64), b: (u64, u64)| if a.1 < b.0 { Some(true) } else { (a.0 >= b.1).then_some(false) };
    match how {
        32 | 33 => (a.1 < b.0 || b.1 < a.0).then_some(how == 33),
        34 => under(b, a),
        35 => under(a, b).map(|t| !t),
        36 => under(a, b),
        37 => under(b, a).map(|t| !t),
        _ => None,
    }
}

/// What is known of questions: by the value, and by what is asked.
type Known = (HashMap<Value, bool>, HashMap<Key, bool>);

/// Puts the answer in the place of each question that a branch above has settled, and says how often.
fn known_from_above(p: &mut Program, flow: &Flow, kept: &HashSet<usize>, constant: impl Fn(bool) -> Value) -> u64 {
    let asks = |i: &&Inst| matches!(i.code, code::CMP | code::BIN);
    let lines: HashMap<Value, Inst> = p.blocks.iter().flatten().filter(asks).filter_map(|i| Some((i.id?, i.clone()))).collect();
    let mut below = vec![vec![]; p.blocks.len()];
    flow.order.iter().skip(1).for_each(|&b| below[flow.above[b]].push(b));
    let mut known: Vec<Rc<Known>> = vec![Rc::default(); p.blocks.len()];
    let mut open = vec![(0, Rc::<Known>::default())];
    let mut found = 0;
    while let Some((b, mut here)) = open.pop() {
        if let &[from] = &flow.before[b][..]
            && let Some((c, yes, _)) = p.question(from)
        {
            learn(p, &lines, Rc::make_mut(&mut here), c, b == yes, DEEP);
        }
        for i in &mut p.blocks[b] {
            if i.is_phi() || i.code == code::BR && kept.contains(&b) {
                continue;
            }
            for a in &mut i.args {
                if let Some(&t) = here.0.get(a) {
                    *a = constant(t);
                    found += 1;
                }
            }
            if let (code::CMP, Some(id)) = (i.code, i.id)
                && let Some(&t) = here.1.get(&i.key())
            {
                Rc::make_mut(&mut here).0.insert(id, t);
            }
        }
        open.extend(below[b].iter().map(|&s| (s, here.clone())));
        known[b] = here;
    }
    for i in p.blocks.iter_mut().flatten().filter(|i| i.is_phi()) {
        for (a, &from) in i.args.iter_mut().zip(&i.imm[1..]) {
            if let Some(&t) = known[from as usize].0.get(a) {
                *a = constant(t);
                found += 1;
            }
        }
    }
    found
}

/// What is known once `c` is known to be `t`.
fn learn(p: &Program, lines: &HashMap<Value, Inst>, known: &mut Known, c: Value, t: bool, deep: u32) {
    if p.truth(c).is_some() || deep == 0 {
        return;
    }
    known.0.insert(c, t);
    let Some(i) = lines.get(&c) else { return };
    if i.code == code::CMP {
        known.1.insert(i.key(), t);
        if i.imm.len() == 1
            && let Some(how) = opposite(i.imm[0])
        {
            known.1.insert((i.code, i.args.clone(), vec![how]), !t);
        }
    } else if let Some(of) = negated(p, i) {
        learn(p, lines, known, of, !t, deep - 1);
    } else if i.imm[0] == if t { bin::AND } else { bin::OR } {
        i.args.iter().for_each(|&a| learn(p, lines, known, a, t, deep - 1));
    }
}

/// Puts other values in the place of some, but where a loop is left, and says how often.
fn replace_but(p: &mut Program, by: &HashMap<Value, Value>, kept: &HashSet<usize>) -> u64 {
    let mut found = 0;
    for (b, lines) in p.blocks.iter_mut().enumerate() {
        for a in lines.iter_mut().filter(|i| i.code != code::BR || !kept.contains(&b)).flat_map(|i| &mut i.args) {
            let new = last(by, *a);
            found += u64::from(std::mem::replace(a, new) != new);
        }
    }
    found
}

/// The blocks that end with a way out of a loop.
fn exits(p: &Program, flow: &Flow) -> HashSet<usize> {
    // (Most programs have no way back, and then there are none.)
    if !flow.order.iter().any(|&b| flow.after[b].iter().any(|&s| flow.dominates(s, b))) {
        return HashSet::new();
    }
    let out = |&b: &usize| p.question(b).is_some() && flow.leads(b, b, None) && flow.after[b].iter().any(|&s| s != b && !flow.leads(s, b, None));
    flow.order.iter().copied().filter(out).collect()
}

/// Whether the program may lose what only the other answer of `b` leads to: nothing its signatures or its flags tell of, and no last call of a
/// function.
fn can_lose(p: &Program, b: usize, to: usize) -> bool {
    let (mut seen, mut open) = (vec![false; p.blocks.len()], vec![0]);
    seen[0] = true;
    while let Some(x) = open.pop() {
        let after = if x == b { vec![to] } else { p.successors(x) };
        open.extend(after.into_iter().filter(|&s| !std::mem::replace(&mut seen[s], true)));
    }
    let free = |i: &Inst| match i.code {
        code::RET => false,
        code::CALL => p.kind(i) != Kind::Other && p.op(i) != Some(dx::LOAD_INPUT) || matches!(p.op(i), Some(dx::RAW_STORE | dx::ATOMIC)),
        _ => true,
    };
    let calls = |b: &(&Vec<Inst>, &bool)| b.0.iter().filter(|i| i.code == code::CALL).map(|i| i.args[0]).collect::<Vec<_>>();
    let called: HashSet<Value> = p.blocks.iter().zip(&seen).filter(|b| *b.1).flat_map(|b| calls(&b)).collect();
    p.blocks.iter().zip(&seen).filter(|b| !*b.1).all(|b| b.0.iter().all(free) && calls(&b).iter().all(|f| called.contains(f)))
}

/// A value that is made in several places is made once: in the first, where that stands before the others, or else above them, where more than
/// one of them may run in one go.
fn above(p: &mut Program) -> u64 {
    let flow = Flow::of(p);
    let found = alike(p, &flow, |i| matches!(p.kind(i), Kind::Alu | Kind::Fixed).then(|| (i.key(), 0)), |_, _| true);
    let found = found.put_into(p);
    let defs = Defs::of(p);
    let place = places(p);
    let mut same: HashMap<Key, Vec<(usize, Value)>> = HashMap::new();
    for &b in &flow.order {
        for i in p.blocks[b].iter().filter(|i| p.kind(i) == Kind::Alu && !Program::traps(i)) {
            if let Some(id) = i.id {
                same.entry(i.key()).or_default().push((b, id));
            }
        }
    }
    let mut groups: Vec<_> = same.into_iter().filter(|g| g.1.len() > 1).collect();
    groups.sort_unstable_by_key(|g| place[&g.1[0].1]);
    let mut by = HashMap::new();
    let mut up: Vec<(usize, Inst)> = vec![];
    for (key, made) in groups {
        if up.len() as u64 >= RAISED {
            break;
        }
        let first = made[0];
        let top = made.iter().fold(first.0, |top, m| flow.meeting(top, m.0));
        let at = made.iter().map(|m| place[&m.1]);
        let near = at.clone().max().zip(at.min()).is_some_and(|(far, near)| far - near <= FAR);
        let there = key.1.iter().all(|&a| !by.contains_key(&a) && defs.block(a).is_none_or(|b| flow.dominates(b, top)));
        // (The two arms of one question count for one.)
        if near && top != first.0 && there && made[1..].iter().any(|m| flow.leads(first.0, m.0, Some(top))) {
            by.extend(made[1..].iter().map(|m| (m.1, first.1)));
            up.extend(defs.get(first.1).map(|i| (top, i.clone())));
        }
    }
    let raised = up.len() as u64;
    let gone: HashSet<Value> = by.keys().copied().chain(up.iter().filter_map(|u| u.1.id)).collect();
    p.take_out(|id| gone.contains(&id));
    up.into_iter().for_each(|(b, i)| p.put_last(b, i));
    p.replace(&by);
    found + raised
}

/// Where each value stands, all blocks in one row.
fn places(p: &Program) -> HashMap<Value, usize> {
    p.blocks.iter().flatten().enumerate().filter_map(|(n, i)| Some((i.id?, n))).collect()
}

/// Values that have others to stand for them.
struct Alike(HashMap<Value, Value>);

impl Alike {
    fn put_into(self, p: &mut Program) -> u64 {
        p.take_out(|id| self.0.contains_key(&id));
        p.replace(&self.0);
        self.0.len() as u64
    }
}

/// Finds an earlier value for each that is `same` with it and stands below it. What is the same has one key, and the earlier has all the bits of
/// the later. `holds` says whether it is still so for an instruction, from one block and line to another.
fn alike(p: &Program, flow: &Flow, same: impl Fn(&Inst) -> Option<(Key, u64)>, holds: impl Fn(&Inst, [(usize, usize); 2]) -> bool) -> Alike {
    let place = places(p);
    let mut by: HashMap<Value, Value> = HashMap::new();
    let mut first: HashMap<Key, Vec<(usize, usize, Value, u64)>> = HashMap::new();
    for &b in &flow.order {
        for (n, i) in p.blocks[b].iter().enumerate() {
            let Some(id) = i.id else { continue };
            let Some((mut key, bits)) = same(i) else { continue };
            key.1.iter_mut().for_each(|a| *a = last(&by, *a));
            let there = first.entry(key).or_default();
            let old = there.iter().rev().find(|f| {
                f.3 & bits == bits && flow.dominates(f.0, b) && place[&f.2].abs_diff(place[&id]) <= FAR && holds(i, [(f.0, f.1), (b, n)])
            });
            match old {
                Some(old) => drop(by.insert(id, old.2)),
                None => there.push((b, n, id, bits)),
            }
        }
    }
    Alike(by)
}

/// Memory is not read again where the answer is still there.
///
/// Two reads of one place give one value if every lane that does the second has done the first and nothing may have changed the memory in
/// between: for a view for reading no barrier, for one that can be written no write either, and that only within a block.
fn repeats(p: &mut Program) -> u64 {
    let flow = Flow::of(p);
    let (defs, whole) = (Defs::of(p), whole_answers(p));
    let waits = p.blocks.iter().flatten().any(|i| p.changes(i, false));
    let same = |i: &Inst| {
        if p.kind(i) != Kind::Read {
            return None;
        }
        let mut key = i.key();
        // A load of fewer words has what one of more has.
        let parts = p.op(i) == Some(dx::RAW_LOAD) && i.args.len() == 7 && !i.id.is_some_and(|id| whole.contains(&id));
        let mask = p.int(key.1[key.1.len().min(6) - 1]).filter(|_| parts);
        if mask.is_some() {
            key.1.remove(5);
        }
        Some((key, mask.unwrap_or(0)))
    };
    let holds = |i: &Inst, [from, to]: [(usize, usize); 2]| {
        let writable = p.writable(i.args[2], &defs);
        if from.0 == to.0 { !p.blocks[from.0][from.1..to.1].iter().any(|i| p.changes(i, writable)) } else { !writable && !waits }
    };
    alike(p, &flow, same, holds).put_into(p)
}

/// An atomic that one lane does for its wave is given a place the driver does not take for one of the whole wave, or it has the lanes gathered a
/// second time: the number of the lane from the first that runs, which is 0 where a single lane runs, is added.
fn one_lane(p: &mut Program) -> u64 {
    let flow = Flow::of(p);
    let defs = Defs::of(p);
    // (The functions have to be there, with a call to go by.)
    let call = |op: u32, kind: &str| {
        let is = |i: &&Inst| p.op(i) == Some(op) && p.names.called.get(&i.args[0]).is_some_and(|n| n.ends_with(kind));
        p.blocks.iter().flatten().find(is).cloned()
    };
    let (Some(lane), Some(first)) = (call(dx::LANE_INDEX, ""), call(dx::FIRST_LANE, ".i32")) else { return 0 };
    let own = |v: Value| defs.op(p, v, dx::LANE_INDEX).is_some();
    let of_first = |v: Value| defs.op(p, v, dx::FIRST_LANE).is_some_and(|i| own(i.args[2]));
    let is_first = |v: Value| {
        let asks = |i: &Inst| i.code == code::CMP && i.imm[0] == 32 && (of_first(i.args[0]) && own(i.args[1]) || own(i.args[0]) && of_first(i.args[1]));
        defs.op(p, v, dx::IS_FIRST_LANE).is_some() || defs.get(v).is_some_and(asks)
    };
    let alone: Vec<usize> = flow.order.iter().filter_map(|&b| p.question(b)).filter(|q| is_first(q.0) && flow.under(q.1, q.1)).map(|q| q.1).collect();
    let mut at: Vec<(usize, usize)> = vec![];
    for (b, lines) in p.blocks.iter().enumerate().filter(|(b, _)| alone.iter().any(|&a| flow.dominates(a, *b))) {
        let gathered = |i: &Inst| p.op(i) == Some(dx::ATOMIC) && one_for_all(p, &defs, i.args[4], DEEP);
        at.extend(lines.iter().enumerate().filter(|l| gathered(l.1)).map(|l| (b, l.0)));
    }
    // (From behind, so that the lines before keep their places.)
    for &(b, n) in at.iter().rev() {
        let [me, head, from, place] = [0; 4].map(|_| p.fresh());
        let sum = |id, op, a, b| Inst { id: Some(id), code: code::BIN, args: vec![a, b], imm: vec![op] };
        let old = std::mem::replace(&mut p.blocks[b][n].args[4], place);
        let (me_line, mut head_line) = (Inst { id: Some(me), ..lane.clone() }, Inst { id: Some(head), ..first.clone() });
        head_line.args[2] = me;
        p.blocks[b].splice(n..n, [me_line, head_line, sum(from, bin::SUB, me, head), sum(place, bin::ADD, old, from)]);
    }
    at.len() as u64
}

/// Whether `v` is one number for the whole wave.
fn one_for_all(p: &Program, defs: &Defs<'_>, v: Value, deep: u32) -> bool {
    let Some(i) = defs.get(v) else { return true };
    let args = |from: usize| deep > 0 && i.args[from..].iter().all(|&a| one_for_all(p, defs, a, deep - 1));
    match (p.op(i), p.kind(i)) {
        (Some(dx::FIRST_LANE | 112..=116 | 119 | 120 | dx::GROUP_ID), _) => true,
        (Some(dx::CBUFFER_LOAD | dx::ANNOTATE | 217), _) => args(2),
        (None, Kind::Alu) => args(0),
        (Some(_), Kind::Alu) => args(2),
        _ => false,
    }
}

/// The number of a view with a mask of the bits that its way to bytes loses (32 each): said to differ between lanes, the driver drops the mask,
/// and it sees by itself that this one does not.
fn marks(p: &mut Program) -> u64 {
    const KEPT: u64 = u32::MAX as u64 >> 5;
    let defs = Defs::of(p);
    let masked = |v: Value| defs.get(v).is_some_and(|i| i.code == code::BIN && i.imm[0] == bin::AND && i.args.iter().any(|&a| p.int(a) == Some(KEPT)));
    // (Not of a sampler, which has another size.)
    let is = |i: &Inst| p.op(i) == Some(dx::HEAP_HANDLE) && p.truth(i.args[3]) == Some(false) && p.truth(i.args[4]) == Some(false) && masked(i.args[2]);
    let mut at: Vec<(usize, usize)> = vec![];
    for (b, lines) in p.blocks.iter().enumerate() {
        at.extend(lines.iter().enumerate().filter(|l| is(l.1)).map(|l| (b, l.0)));
    }
    if at.is_empty() {
        return 0;
    }
    let Some(yes) = p.constant(1, 1) else { return 0 };
    at.iter().for_each(|&(b, n)| p.blocks[b][n].args[4] = yes);
    at.len() as u64
}

/// Ray queries that are never in use together are one object, started again. In use is one from its trace to the last line that may ask it.
fn shared_rays(p: &mut Program) -> u64 {
    // (Those made at the start: the first of them is there for all others.)
    let made: Vec<(Value, Value)> = p.blocks[0].iter().filter(|i| p.op(i) == Some(dx::NEW_QUERY)).filter_map(|i| Some((i.id?, *i.args.get(2)?))).collect();
    if !(2..=64).contains(&made.len()) {
        return 0;
    }
    let number: HashMap<Value, usize> = made.iter().enumerate().map(|(n, q)| (q.0, n)).collect();
    // What a line does with a query: starts it, or asks it.
    let touch = |i: &Inst| {
        let op = p.op(i).filter(|op| (dx::TRACE..=dx::LAST_OF_QUERY).contains(op))?;
        Some((*number.get(i.args.get(2)?)?, op == dx::TRACE))
    };
    let plain = |i: &Inst| i.args.iter().filter(|a| number.contains_key(a)).count() == usize::from(touch(i).is_some());
    if !p.blocks.iter().flatten().all(plain) {
        return 0;
    }
    let flow = Flow::of(p);
    let (mut beside, mut into) = (vec![0u64; made.len()], vec![0u64; p.blocks.len()]);
    let mut changed = true;
    while changed {
        changed = false;
        for &b in flow.order.iter().rev() {
            let mut live = flow.after[b].iter().fold(0, |all, &s| all | into[s]);
            for (n, starts) in p.blocks[b].iter().rev().filter_map(touch) {
                if starts {
                    live &= !(1 << n);
                    beside[n] |= live;
                } else {
                    live |= 1 << n;
                }
            }
            changed |= std::mem::replace(&mut into[b], live) != live;
        }
    }
    // (One that may be asked without a start is not to be understood.)
    if into[0] != 0 {
        return 0;
    }
    for n in 0..made.len() {
        for m in 0..made.len() {
            beside[m] |= (beside[n] >> m & 1) << n;
        }
    }
    let mut held: Vec<(usize, u64)> = vec![];
    let mut by = HashMap::new();
    for (n, q) in made.iter().enumerate() {
        match held.iter_mut().find(|h| h.1 & beside[n] == 0 && made[h.0].1 == q.1) {
            Some(h) => {
                h.1 |= 1 << n;
                by.insert(q.0, made[h.0].0);
            }
            None => held.push((n, 1 << n)),
        }
    }
    Alike(by).put_into(p)
}

#[cfg(test)]
mod tests {
    use larp_shader::emit::validator::Validator;

    use super::*;

    // A reader of what `dxc -dumpbin` shows of a program of the pack, as far as these tests need it.

    const TYPES: [&str; 7] = ["void", "i1", "i8", "i32", "float", "%dx.types.Handle", "%dx.types.ResRet.i32"];

    #[derive(Default)]
    struct Text {
        p: Option<Program>,
        values: HashMap<String, Value>,
        below: Value,
    }

    impl Text {
        fn p(&mut self) -> &mut Program {
            self.p.get_or_insert_with(|| {
                let mut names = Names { types: vec![Ty::Void, Ty::Int(1), Ty::Int(8), Ty::Int(32), Ty::Else, Ty::Else, Ty::Struct(vec![3; 5])], ..Names::default() };
                (0..TYPES.len() as u64).for_each(|n| names.types.push(Ty::Function(n)));
                Program { names, base: 1000, next: 1000, added: vec![], blocks: vec![] }
            })
        }

        fn below(&mut self, word: &str) -> (Value, bool) {
            if let Some(&v) = self.values.get(word) {
                return (v, false);
            }
            self.below += 1;
            self.values.insert(word.to_owned(), self.below);
            (self.below, true)
        }

        /// The value of a word like `i32 4`, `float %x` or `i32 undef`.
        fn value(&mut self, ty: &str, word: &str) -> Value {
            if word.starts_with('%') {
                let next = self.p().next;
                let v = *self.values.entry(word.to_owned()).or_insert(next);
                self.p().next += Value::from(v == next);
                return v;
            }
            let (v, new) = self.below(&format!("{ty} {word}"));
            if new && word == "undef" {
                self.p().names.undefined.insert(v);
            } else if new && ty.starts_with('i') {
                let bits: u32 = ty[1..].parse().unwrap();
                let n = match word {
                    "true" => 1,
                    "false" => 0,
                    n => n.parse::<i64>().unwrap() as u64 & (u64::MAX >> (64 - bits)),
                };
                self.p().names.ints.insert(v, (bits, n));
            } else if let Some(kind) = word.strip_prefix("props:") {
                let kind = self.value("i32", kind);
                self.p().names.sets.insert(v, vec![kind]);
            }
            v
        }

        fn args(&mut self, list: &str) -> Vec<Value> {
            list.split(", ").map(|a| a.rsplit_once(' ').unwrap()).map(|(ty, v)| self.value(ty, v)).collect()
        }

        fn line(&mut self, line: &str, labels: &HashMap<&str, u64>) -> Inst {
            let (name, rest) = line.split_once(" = ").map_or((None, line), |(n, r)| (Some(n), r));
            let (word, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            let ty = |t: &str| TYPES.iter().position(|x| *x == t).unwrap() as u64;
            let label = |l: &str| labels[l.trim_start_matches("label ").trim_start_matches('%')];
            let bins = [("add", 0), ("fadd", 0), ("sub", 1), ("mul", 2), ("fmul", 2), ("udiv", 3), ("shl", 7), ("lshr", 8), ("and", 10), ("or", 11), ("xor", 12)];
            let (code, args, imm) = if let Some(&(_, op)) = bins.iter().find(|b| b.0 == word) {
                let (ty, both) = rest.split_once(' ').unwrap();
                let (a, b) = both.split_once(", ").unwrap();
                (code::BIN, vec![self.value(ty, a), self.value(ty, b)], vec![op])
            } else {
                match word {
                    "icmp" | "fcmp" => {
                        let [how, ty, a, b] = rest.splitn(4, ' ').collect::<Vec<_>>()[..] else { panic!("{line}") };
                        let all = [("oeq", 1), ("olt", 4), ("une", 14), ("eq", 32), ("ne", 33), ("ugt", 34), ("uge", 35), ("ult", 36), ("ule", 37), ("sgt", 38), ("sge", 39), ("slt", 40), ("sle", 41)];
                        let how = all.iter().find(|x| x.0 == how).unwrap().1;
                        (code::CMP, vec![self.value(ty, a.trim_end_matches(',')), self.value(ty, b)], vec![how])
                    }
                    "zext" => {
                        let (from, to) = rest.split_once(" to ").unwrap();
                        (code::CAST, self.args(from), vec![ty(to), 1])
                    }
                    "select" => {
                        let all = self.args(rest);
                        (code::SELECT, vec![all[1], all[2], all[0]], vec![])
                    }
                    "extractvalue" => {
                        let (from, n) = rest.rsplit_once(", ").unwrap();
                        (code::EXTRACT, self.args(from), vec![n.parse().unwrap()])
                    }
                    "phi" => {
                        let (t, ways) = rest.split_once(' ').unwrap();
                        let ways: Vec<_> = ways.split("], ").map(|w| w.trim_matches(['[', ']', ' ']).split_once(", ").unwrap()).collect();
                        let args = ways.iter().map(|w| self.value(t, w.0)).collect();
                        (code::PHI, args, [ty(t)].into_iter().chain(ways.iter().map(|w| label(w.1))).collect())
                    }
                    "call" => {
                        let (front, args) = rest.trim_end_matches(')').split_once('(').unwrap();
                        let (ret, f) = front.split_once(" @").unwrap();
                        let (f_value, _) = self.below(f);
                        self.p().names.called.insert(f_value, f.to_owned());
                        let args = [f_value].into_iter().chain(self.args(args)).collect();
                        (code::CALL, args, vec![0, 1 << 15, TYPES.len() as u64 + ty(ret)])
                    }
                    "br" => match rest.split(", ").collect::<Vec<_>>()[..] {
                        [to] => (code::BR, vec![], vec![label(to)]),
                        [c, yes, no] => (code::BR, self.args(c), vec![label(yes), label(no)]),
                        _ => panic!("{line}"),
                    },
                    "ret" => (code::RET, vec![], vec![]),
                    _ => panic!("{line}"),
                }
            };
            Inst { id: name.map(|n| self.value("", n)), code, args, imm }
        }
    }

    /// Each block behind its label; the first has none.
    fn program(text: &str) -> Program {
        let lines: Vec<&str> = text.lines().map(|l| l.split("  ;").next().unwrap().trim()).filter(|l| !l.is_empty()).collect();
        let labels: HashMap<&str, u64> = lines.iter().filter_map(|l| l.strip_suffix(':')).enumerate().map(|(n, l)| (l, n as u64 + 1)).collect();
        let mut t = Text::default();
        let mut blocks = vec![vec![]];
        for line in lines {
            if line.ends_with(':') {
                blocks.push(vec![]);
            } else {
                let i = t.line(line, &labels);
                blocks.last_mut().unwrap().push(i);
            }
        }
        t.p().blocks = blocks;
        let p = t.p.unwrap();
        assert!(p.sound(), "{text}");
        p
    }

    // One lane of a program, where all that is not whole numbers and ways is a hash of what it was made of.

    fn hash(of: &[u64]) -> u64 {
        of.iter().fold(0x9e37_79b9_7f4a_7c15, |h: u64, &v| {
            let h = (h ^ v).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            h ^ (h >> 29)
        })
    }

    /// What the program did to the world, line by line, and whether it came to its end.
    fn run(p: &Program, seed: u64) -> (Vec<u64>, bool) {
        let defs = Defs::of(p);
        let mut values: HashMap<Value, u64> = HashMap::new();
        let (mut did, mut from, mut b) = (vec![], usize::MAX, 0);
        // Changes of what views for reading show, of what the others show, and of the group's memory.
        let (mut waits, mut writes, mut group) = (0, 0, 0);
        let mut rays: HashMap<u64, u64> = HashMap::new();
        let fit = |h: u64, ty: Option<&Ty>| match ty {
            Some(Ty::Int(1)) => h >> 7 & 1,
            // (Small ones too, or no question about them has two answers.)
            Some(Ty::Int(bits)) => if h & 1 == 0 { h >> 8 & 0x1f } else { h >> 8 & (u64::MAX >> (64 - bits)) },
            _ => h,
        };
        let types: HashMap<Value, Option<Ty>> = p.blocks.iter().flatten().filter_map(|i| i.id).map(|v| (v, p.type_of(v, &defs, 64))).collect();
        for _ in 0..3000 {
            let phis: Vec<_> = p.blocks[b].iter().take_while(|i| i.is_phi()).map(|i| (i.id.unwrap(), i.on(from).unwrap())).collect();
            let get = |values: &HashMap<Value, u64>, v: Value| values.get(&v).copied().or_else(|| p.int(v)).unwrap_or_else(|| hash(&[seed, v.into()]));
            let new: Vec<_> = phis.iter().map(|&(id, v)| (id, get(&values, v))).collect();
            values.extend(new);
            for i in &p.blocks[b][phis.len()..] {
                let a: Vec<u64> = i.args.iter().map(|&v| get(&values, v)).collect();
                let ty = i.id.and_then(|id| types[&id].as_ref());
                let whole = matches!(ty, Some(Ty::Int(_)));
                let op = p.op(i);
                let all = || hash(&[&[i.code.into()], &i.imm[..], &a].concat());
                let v = match (i.code, op) {
                    (code::RET, _) => return (did, true),
                    (code::BR, _) => {
                        (from, b) = (b, i.imm[usize::from(a.first() == Some(&0))] as usize);
                        break;
                    }
                    (code::BIN, _) if whole => {
                        let (x, y) = (a[0], a[1]);
                        match i.imm[0] {
                            bin::ADD => x.wrapping_add(y),
                            bin::SUB => x.wrapping_sub(y),
                            2 => x.wrapping_mul(y),
                            bin::SHL if y < 32 => x << y,
                            bin::LSHR if y < 32 => x >> y,
                            bin::AND => x & y,
                            bin::OR => x | y,
                            bin::XOR => x ^ y,
                            _ => all(),
                        }
                    }
                    (code::CMP, _) => {
                        let (x, y) = (a[0], a[1]);
                        let (sx, sy) = (x as u32 as i32, y as u32 as i32);
                        u64::from(match i.imm[0] {
                            1 | 32 => x == y,
                            14 | 33 => x != y,
                            34 => x > y,
                            35 => x >= y,
                            36 => x < y,
                            37 => x <= y,
                            38 => sx > sy,
                            39 => sx >= sy,
                            40 => sx < sy,
                            41 => sx <= sy,
                            _ => all() >> 9 & 1 != 0,
                        })
                    }
                    (code::CAST, _) if whole && i.imm[1] <= 1 => a[0],
                    (code::SELECT, _) => a[usize::from(a[2] == 0)],
                    // (A raw load is asked for a word here.)
                    (code::EXTRACT, _) => {
                        let of = defs.get(i.args[0]).filter(|d| p.op(d) == Some(dx::RAW_LOAD) && i.imm[0] < 4);
                        let h = match of {
                            Some(d) => {
                                assert!(get(&values, d.args[5]) >> i.imm[0] & 1 == 1, "a word nobody loaded");
                                hash(&[a[0], get(&values, d.args[3]).wrapping_add(4 * i.imm[0]) & 0xffff_ffff])
                            }
                            None => hash(&[a[0], i.imm[0]]),
                        };
                        fit(h, ty)
                    }
                    (code::LOAD, _) => fit(hash(&[seed, a[0], group]), ty),
                    (code::STORE | code::RMW | code::SWAP, _) => {
                        group += 1;
                        did.push(all());
                        fit(all() ^ group, ty)
                    }
                    (_, Some(dx::UMIN)) => a[2].min(a[3]),
                    (_, Some(dx::UMAX)) => a[2].max(a[3]),
                    (_, Some(dx::UBFE)) if (1..32).contains(&a[2]) && a[3] < 32 => a[4] >> a[3] & ((1 << a[2]) - 1),
                    (_, Some(dx::IS_FIRST_LANE)) => 1,
                    (_, Some(dx::LANE_INDEX)) => 5,
                    (_, Some(dx::FIRST_LANE)) => a[2],
                    // (Whether its number differs between lanes is nothing to one.)
                    (_, Some(dx::HEAP_HANDLE)) => hash(&a[1..4]),
                    (_, Some(dx::NEW_QUERY)) => i.id.unwrap().into(),
                    (_, Some(op @ dx::TRACE..=dx::LAST_OF_QUERY)) => {
                        let ray = rays.entry(a[2]).or_default();
                        *ray = hash(&[&[if op == dx::TRACE { seed } else { *ray }, a[1]], &a[3..]].concat());
                        did.push(*ray);
                        fit(*ray, ty)
                    }
                    (code::CALL, _) => {
                        let writable = p.kind(i) == Kind::Read && p.writable(i.args[2], &defs);
                        match p.kind(i) {
                            Kind::Read if op == Some(dx::RAW_LOAD) => hash(&[seed, a[2], a[4], waits, if writable { writes } else { 0 }]),
                            Kind::Read => hash(&[seed, all(), waits, if writable { writes } else { 0 }]),
                            Kind::Other => {
                                did.push(all());
                                (waits, writes) = (waits + u64::from(p.changes(i, false)), writes + u64::from(p.changes(i, true)));
                                fit(hash(&[seed, all(), did.len() as u64]), ty)
                            }
                            _ => fit(hash(&[seed, all()]), ty),
                        }
                    }
                    _ => fit(all(), ty),
                };
                if let Some(id) = i.id {
                    values.insert(id, if let Some(Ty::Int(bits)) = ty { v & (u64::MAX >> (64 - bits)) } else { v });
                }
            }
        }
        (did, false)
    }

    /// Whether both do the same, as far as both come.
    fn same(a: &Program, b: &Program, seeds: u64) -> Result<(), String> {
        for seed in 0..seeds {
            let ((x, x_ends), (y, y_ends)) = (run(a, seed), run(b, seed));
            let n = x.len().min(y.len());
            if x[..n] != y[..n] || x_ends && x.len() < y.len() || y_ends && y.len() < x.len() {
                return Err(format!("seed {seed}: {} and {} effects", x.len(), y.len()));
            }
        }
        Ok(())
    }

    /// The program behind the passes called `names`, and how often each of them found something.
    fn after(text: &str, names: &str) -> (Program, Vec<u64>) {
        let before = program(text);
        let mut p = before.clone();
        let savings = Savings::parse(names, Driver::Nvidia).unwrap();
        let hits = p.run(savings).unwrap_or_default();
        assert!(p.sound());
        same(&before, &p, 64).unwrap();
        // It can be written, and nothing in it is left without a number.
        assert!(p.items().is_some());
        (p, ROWS.iter().filter(|r| savings.has(r.saving)).map(|r| hits[r.saving as usize]).collect())
    }

    fn count(p: &Program, is: impl Fn(&Program, &Inst) -> bool) -> usize {
        p.blocks.iter().flatten().filter(|i| is(p, i)).count()
    }

    /// Views as the translator makes them: `%srv`, of bytes to read, and `%uav`, of bytes to write.
    const VIEWS: &str = "
        %1 = call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind bind:0, i32 0, i1 false)
        %srv = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %1, %dx.types.ResourceProperties props:11)
        %2 = call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind bind:1, i32 1, i1 false)
        %uav = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %2, %dx.types.ResourceProperties props:4107)
        %id = call i32 @dx.op.threadId.i32(i32 93, i32 0)
        %low = and i32 %id, 255
    ";

    fn load(to: &str, view: &str, at: &str, mask: u32) -> String {
        format!("{to} = call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle {view}, i32 {at}, i32 undef, i8 {mask}, i32 4)\n")
    }

    fn word(to: &str, of: &str, n: u32) -> String {
        format!("{to} = extractvalue %dx.types.ResRet.i32 {of}, {n}\n")
    }

    fn store(at: &str, v: &str) -> String {
        format!("call void @dx.op.rawBufferStore.i32(i32 140, %dx.types.Handle %uav, i32 {at}, i32 undef, i32 {v}, i32 undef, i32 undef, i32 undef, i8 1, i32 4)\n")
    }

    const BARRIER: &str = "call void @dx.op.barrier(i32 80, i32 11)\n";

    fn raw_loads(p: &Program) -> (u64, u64) {
        let m = p.metrics();
        (m.raw_loads, m.raw_words)
    }

    // The choice

    #[test]
    fn each_pass_has_a_row_and_a_name_of_its_own() {
        for (n, r) in ROWS.iter().enumerate() {
            assert_eq!(r.saving as usize, n, "{}", r.name);
            assert_eq!(ROWS.iter().filter(|o| o.name == r.name).count(), 1, "{}", r.name);
            assert_eq!(Savings::NONE.with(r.name, true).unwrap().names(), r.name);
            assert!(!Savings::ALL.with(r.name, false).unwrap().has(r.saving));
        }
        assert_eq!((Savings::NONE.with("levels", false), Savings::NONE.names()), (None, String::new()));
    }

    #[test]
    fn each_driver_has_its_own_list() {
        let without = |names: &[&str]| names.iter().fold(Savings::ALL, |all, n| all.with(n, false).unwrap());
        assert_eq!(Savings::of(Driver::Nvidia), without(&["one-lane", "marks", "shared-rays"]));
        assert_eq!(Savings::of(Driver::IntelArc), Savings::of(Driver::Nvidia));
        assert_eq!(Savings::of(Driver::AmdWindows), without(&["shared-rays"]));
        assert_eq!(Savings::of(Driver::AmdRadv), without(&["one-lane", "marks"]));
        let driver = |card: &str| Driver::of(card.parse().unwrap());
        assert_eq!(["nvidia-32+half", "nvidia-32+wine", "amd-64", "amd-64+wine", "other-32"].map(driver), [
            Driver::Nvidia,
            Driver::Nvidia,
            Driver::AmdWindows,
            Driver::AmdRadv,
            Driver::IntelArc
        ]);
    }

    #[test]
    fn the_switch_is_read_as_it_is_written_down() {
        for driver in [Driver::Nvidia, Driver::AmdWindows, Driver::AmdRadv, Driver::IntelArc] {
            let read = |said: &str| Savings::parse(said, driver).unwrap();
            let own = Savings::of(driver);
            assert_eq!(["", " ", "0", "off", "none", "None"].map(read), [Savings::NONE; 6]);
            assert_eq!(["1", "on", "default", " DEFAULT ,"].map(read), [own; 4]);
            assert_eq!(read("all"), Savings::ALL);
            assert_eq!(read("-above"), own.with("above", false).unwrap());
            assert_eq!(read("+marks,-above,+shared-rays").names(), read("default, +shared-rays, +marks, -above").names());
            assert_eq!(read("all,-marks"), Savings::ALL.with("marks", false).unwrap());
            assert_eq!(read("repeats, neighbours").names(), "neighbours,repeats");
            assert_eq!(read("none,+again,-again"), Savings::NONE);
            let why = Savings::parse("+neighbors", driver).unwrap_err();
            assert!(why.contains("neighbors") && why.contains("neighbours"), "{why}");
        }
    }

    #[test]
    fn a_fingerprint_is_of_what_runs_and_of_nothing_else() {
        let read = |said: &str| Savings::parse(said, Driver::Nvidia).unwrap();
        assert_eq!((Savings::NONE.fingerprint(), Savings::NONE.suffix()), (None, String::new()));
        // However it was asked for.
        assert_eq!(read("repeats,above").fingerprint(), read("none,+above,-marks,+repeats").fingerprint());
        assert_eq!(Savings::of(Driver::Nvidia).fingerprint(), Savings::of(Driver::IntelArc).fingerprint());
        let all: HashSet<[u8; 32]> = (1..=Savings::ALL.0).map(|bits| Savings(bits).fingerprint().unwrap()).collect();
        assert_eq!(all.len(), Savings::ALL.0 as usize);
        assert_ne!(read("above").suffix(), read("repeats").suffix());
    }

    #[test]
    fn a_report_says_what_was_won() {
        let before = Metrics { instructions: 200, raw_loads: 8, raw_words: 8, ..Metrics::NOTHING };
        let one = Report { seen: 1, changed: 1, before, after: Metrics { instructions: 190, raw_loads: 2, ..before }, hits: [0, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0] };
        let mut all = Report { seen: 3, ..Report::NOTHING };
        all.add(&one);
        all.add(&one);
        let said = all.to_string();
        for part in ["2 of 3 programs", "instructions 400 -> 380 (-5.00 %)", "raw loads 16 -> 4 (-75.00 %)", "words a raw load 1.00 -> 4.00", "neighbours 12"] {
            assert!(said.contains(part), "{said}");
        }
        assert!(!said.contains("twins"));
    }

    // The passes

    #[test]
    fn words_side_by_side_are_one_load() {
        let text = [
            VIEWS,
            "%at = shl i32 %low, 4\n%b = add i32 %at, 4\n%c = add i32 %at, 8\n%d = add i32 %at, 12\n",
            // (The second word first: the place of the first is known there.)
            &load("%y", "%srv", "%b", 1),
            &load("%x", "%srv", "%at", 1),
            &load("%zw", "%srv", "%c", 3),
            &[word("%y0", "%y", 0), word("%x0", "%x", 0), word("%z0", "%zw", 0), word("%w0", "%zw", 1)].concat(),
            &[store("0", "%x0"), store("4", "%y0"), store("8", "%z0"), store("12", "%w0")].concat(),
            "ret void",
        ]
        .concat();
        let (p, hits) = after(&text, "neighbours");
        assert_eq!((raw_loads(&p), &hits[..]), ((1, 4), &[2][..]));
    }

    #[test]
    fn words_apart_or_that_may_go_round_are_not() {
        let two = |first: &str, second: &str, between: &str, view: &str| {
            let text = [VIEWS, first, second, &load("%x", view, "%at", 1), between, &load("%y", view, "%b", 1), &word("%x0", "%x", 0), &word("%y0", "%y", 0), &store("0", "%x0"), &store("4", "%y0"), "ret void"];
            raw_loads(&after(&text.concat(), "neighbours").0)
        };
        let (near, four) = ("%at = shl i32 %low, 4\n", "%b = add i32 %at, 4\n");
        assert_eq!(two(near, four, "", "%srv"), (1, 2));
        // A gap of a word, and a number of which nothing is known.
        assert_eq!(two(near, "%b = add i32 %at, 8\n", "", "%srv"), (2, 2));
        assert_eq!(two("%at = shl i32 %id, 4\n", four, "", "%srv"), (2, 2));
        // A store is nothing to a view for reading, a barrier is; and both are to one that can be written.
        let stores = store("64", "%low");
        assert_eq!([(&stores[..], "%srv"), (BARRIER, "%srv"), (&stores, "%uav"), ("", "%uav")].map(|(b, v)| two(near, four, b, v)), [(1, 2), (2, 2), (2, 2), (1, 2)]);
        // Who asks whether the memory is there asks it of that load.
        let status = word("%s", "%x", 4) + &store("8", "%s");
        assert_eq!(two(near, four, &status, "%srv"), (2, 2));
    }

    #[test]
    fn memory_is_read_once() {
        let twice = |between: &str, view: &str, mask: u32| {
            let text = [VIEWS, &load("%x", view, "%low", 3), between, &load("%y", view, "%low", mask), &word("%x1", "%x", 1), &word("%y0", "%y", 0), &store("0", "%x1"), &store("4", "%y0"), "ret void"];
            raw_loads(&after(&text.concat(), "repeats").0).0
        };
        let stores = store("64", "%low");
        assert_eq!([twice("", "%srv", 3), twice("", "%srv", 1), twice("", "%srv", 7)], [1, 1, 2]);
        assert_eq!([twice(&stores, "%srv", 1), twice(BARRIER, "%srv", 1)], [1, 2]);
        assert_eq!([twice("", "%uav", 1), twice(&stores, "%uav", 1)], [1, 2]);
    }

    #[test]
    fn a_read_in_an_arm_has_what_was_read_above() {
        let text = |barrier: &str| {
            let arm = [load("%y", "%srv", "%low", 1), word("%y0", "%y", 0), store("4", "%y0")].concat();
            [VIEWS, &load("%x", "%srv", "%low", 1), &word("%x0", "%x", 0), &store("0", "%x0"), barrier, "%c = icmp eq i32 %x0, 7\nbr i1 %c, label %t, label %e\nt:\n", &arm, "br label %e\ne:\nret void"].concat()
        };
        assert_eq!(raw_loads(&after(&text(""), "repeats").0).0, 1);
        assert_eq!(raw_loads(&after(&text(BARRIER), "repeats").0).0, 2);
    }

    #[test]
    fn a_negated_compare_is_the_opposite() {
        let text = |compare: &str| [VIEWS, "%f = call float @dx.op.loadInput.f32(i32 4, i32 0)\n%c = ", compare, "\n%n = xor i1 %c, true\n%v = zext i1 %n to i32\n", &store("0", "%v"), "ret void"].concat();
        let how = |compare: &str| {
            let (p, _) = after(&text(compare), "opposites");
            let only: Vec<u64> = p.blocks[0].iter().filter(|i| i.code == code::CMP).map(|i| i.imm[0]).collect();
            (only[0], count(&p, |_, i| i.code == code::BIN && i.imm[0] == bin::XOR))
        };
        for (a, b) in [("eq", 33), ("ne", 32), ("ugt", 37), ("uge", 36), ("ult", 35), ("ule", 34), ("sgt", 41), ("sge", 40), ("slt", 39), ("sle", 38)] {
            assert_eq!(how(&format!("icmp {a} i32 %id, %low")), (b, 0), "{a}");
        }
        assert_eq!([how("fcmp oeq float %f, %f"), how("fcmp une float %f, %f")], [(14, 0), (1, 0)]);
        // `!(a < b)` is true for a NaN, and `a >= b` is not.
        assert_eq!(how("fcmp olt float %f, %f"), (4, 1));
        for how in 0..64 {
            assert!(opposite(how).is_none_or(|o| opposite(o) == Some(how)), "{how}");
        }
    }

    #[test]
    fn decided_reads_the_i64_sign_bit_as_an_unsigned_upper_bound() {
        let container = crate::ballots::tests::synthetic_pixel_container("cmp_zero");
        let mut read = Read::of(&container).unwrap();
        let p = &mut read.program;
        let zero = p.constant(64, 0).unwrap();
        let high = p.constant(64, 1 << 63).unwrap();
        let cmp = p.fresh();
        let end = p.blocks[0].len() - 1;
        p.blocks[0].insert(end, Inst { id: Some(cmp), code: code::CMP, args: vec![zero, high], imm: vec![36] });

        // The original constant records survive a byte-for-byte round trip even if the pass misreads them.
        let bytes = read.written().unwrap();
        let p = Read::of(&bytes).unwrap().program;
        let cmp = &p.blocks[0][end];
        assert_eq!(answered(&p, u32::from).get(&cmp.id.unwrap()), Some(&1), "0 ult 2^63");
        assert_eq!(p.int(cmp.args[1]), Some(1 << 63));
    }

    #[test]
    fn limits_that_hold_nothing_back_go() {
        let text = |last: u32| {
            [VIEWS, &format!("%m = call i32 @dx.op.binary.i32(i32 40, i32 %low, i32 {last})\n%c = icmp ult i32 %low, {last}\n%v = select i1 %c, i32 %m, i32 9\n"), &store("0", "%v"), "ret void"].concat()
        };
        let left = |last: u32| count(&after(&text(last), "decided").0, |p, i| p.op(i) == Some(dx::UMIN) || matches!(i.code, code::CMP | code::SELECT));
        // (255 is met and never passed: the smaller is the number itself, but the question stays. The function keeps its one call.)
        assert_eq!([256, 255, 254].map(left), [1, 3, 3]);
    }

    #[test]
    fn what_was_answered_is_not_asked_again() {
        let text = [
            VIEWS,
            "%c = icmp eq i32 %low, 3\n%d = icmp ult i32 %id, 90\n%both = and i1 %c, %d\nbr i1 %both, label %t, label %e\nt:\n%n = icmp ne i32 %low, 3\nbr i1 %n, label %a, label %b\na:\n",
            &store("0", "1"),
            "br label %e\nb:\n%v = select i1 %d, i32 5, i32 6\n",
            &store("4", "%v"),
            "br label %e\ne:\nret void",
        ]
        .concat();
        let (p, _) = after(&text, "decided");
        assert_eq!((p.metrics().branches, count(&p, |_, i| i.code == code::SELECT)), (1, 0));
        // What a signature tells of stays, and its branch with it.
        let output = "call void @dx.op.storeOutput.i32(i32 5, i32 0, i32 0, i8 0, i32 1)\n";
        assert_eq!(after(&text.replace(&store("0", "1"), output), "decided").0.metrics().branches, 2);
    }

    #[test]
    fn a_loop_keeps_its_way_out() {
        let text = |out: &str| {
            [VIEWS, "br label %l\nl:\n%n = phi i32 [ 0, %entry ], [ %m, %go ]\n%k = and i32 %n, 63\n%c = ", out, "\nbr i1 %c, label %go, label %e\ngo:\n", &store("0", "%n"), "%m = add i32 %n, 1\n%d = icmp ult i32 %m, 12\nbr i1 %d, label %l, label %e\ne:\nret void"].concat()
        };
        let branches = |out: &str| {
            let text = text(out).replace("%entry", "%first");
            // (The first block has a name here.)
            let text = format!("br label %first\nfirst:\n{text}");
            after(&text, "decided").0.metrics().branches
        };
        assert_eq!([branches("icmp ult i32 %k, 64"), branches("icmp ult i32 %k, 63")], [2, 2]);
    }

    #[test]
    fn a_question_asked_twice_is_asked_once() {
        let text = |between: &str, last: &str| {
            [
                VIEWS,
                "%c = icmp eq i32 %low, 3\nbr i1 %c, label %t, label %m\nt:\n",
                &store("0", "1"),
                "br label %m\nm:\n%v = phi i32 [ 4, %t ], [ %low, %first ]\n",
                between,
                "br i1 %c, label %t2, label %e2\nt2:\n",
                &store("4", "%v"),
                "br label %end\ne2:\n",
                &store("8", "%v"),
                "br label %end\nend:\n",
                last,
                "ret void",
            ]
            .concat()
        };
        let branches = |between: &str, last: &str| {
            let text = format!("br label %first\nfirst:\n{}", text(between, last));
            let p = after(&text, "again").0;
            (p.metrics().branches, count(&p, |_, i| i.is_phi()))
        };
        assert_eq!(branches("", ""), (1, 0));
        // What is asked for behind both is a phi there.
        assert_eq!(branches("", &store("12", "%v")), (1, 1));
        assert_eq!(branches("%x = add i32 %id, 1\n", &store("12", "%x")), (1, 0));
        // What needs something of the first, or does something, stays where it is.
        assert_eq!(branches("%x = add i32 %v, 1\n", &store("12", "%x")).0, 2);
        assert_eq!(branches(BARRIER, "").0, 2);
    }

    /// Both arms read one place, and end with one store.
    fn arms_text(before: &str) -> String {
        let arm = |a: &str, op: &str| {
            [before, &load(&format!("%{a}"), "%srv", "%low", 1), &word(&format!("%{a}0"), &format!("%{a}"), 0), &format!("%{a}1 = {op} i32 %{a}0, 3\n"), &store("0", &format!("%{a}1"))].concat()
        };
        [VIEWS, "%c = icmp eq i32 %low, 3\nbr i1 %c, label %t, label %e\nt:\n", &arm("x", "add"), "br label %m\ne:\n", &arm("y", "mul"), "br label %m\nm:\n%v = phi i32 [ %x1, %t ], [ %y1, %e ]\n", &store("4", "%v"), "ret void"].concat()
    }

    #[test]
    fn what_both_arms_read_is_read_before_them() {
        let (p, hits) = after(&arms_text(""), "arms");
        assert_eq!((raw_loads(&p).0, hits), (1, vec![2]));
        assert!(p.blocks[0].iter().any(|i| p.op(i) == Some(dx::RAW_LOAD)));
        assert_eq!(raw_loads(&after(&arms_text(BARRIER), "arms").0).0, 2);
    }

    #[test]
    fn what_both_arms_end_with_stands_behind_them() {
        // The store of what the phi has already; and then nothing more: a sum and a product are no twins.
        let (p, hits) = after(&arms_text(""), "twins");
        assert_eq!((count(&p, |p, i| p.op(i) == Some(dx::RAW_STORE)), hits), (2, vec![1]));
        assert_eq!(count(&p, |_, i| i.is_phi()), 1);
        // With one operator both the line and its phi go.
        let (p, hits) = after(&arms_text("").replace("mul i32", "add i32"), "arms,twins");
        assert_eq!((count(&p, |_, i| i.is_phi()), hits[0] + hits[1]), (0, 4));
    }

    #[test]
    fn a_value_of_several_places_is_made_above_them() {
        let text = |second: &str| {
            [VIEWS, "%c = icmp eq i32 %low, 3\n%d = icmp eq i32 %low, 5\nbr i1 %c, label %t, label %m\nt:\n%x = mul i32 %low, 11\n", &store("0", "%x"), "br label %", second, "\nm:\nbr i1 %d, label %u, label %e\nu:\n%y = mul i32 %low, 11\n", &store("4", "%y"), "br label %e\ne:\nret void"].concat()
        };
        let made = |second: &str| count(&after(&text(second), "above").0, |_, i| i.code == code::BIN && i.imm[0] == 2);
        // In a row both may run. Where one goes past the other, one of them does.
        assert_eq!([made("m"), made("e")], [1, 2]);
        // What stands before the other stands for it.
        let text = [VIEWS, "%x = mul i32 %low, 11\n%y = mul i32 %low, 11\n%z = mul i32 %y, %x\n", &store("0", "%z"), "ret void"].concat();
        assert_eq!(after(&text, "above").1, [1]);
    }

    #[test]
    fn an_atomic_of_one_lane_gets_a_place_of_its_own() {
        let text = |place: &str, asks: &str| {
            [VIEWS, "%lane = call i32 @dx.op.waveGetLaneIndex(i32 111)\n%head = call i32 @dx.op.waveReadLaneFirst.i32(i32 118, i32 %lane)\n%first = ", asks, "\nbr i1 %first, label %t, label %e\nt:\n%o = call i32 @dx.op.atomicBinOp.i32(i32 78, %dx.types.Handle %uav, i32 0, i32 ", place, ", i32 undef, i32 undef, i32 1)\nbr label %e\ne:\nret void"].concat()
        };
        let first = "icmp eq i32 %head, %lane";
        let hits = |place: &str, asks: &str| after(&text(place, asks), "one-lane").1;
        assert_eq!([hits("16", first), hits("16", "call i1 @dx.op.waveIsFirstLane(i32 110)"), hits("%head", first)], [[1], [1], [1]]);
        // A place that differs already, and lanes that are not alone.
        assert_eq!([hits("%low", first), hits("16", "icmp eq i32 %low, %lane")], [[0], [0]]);
    }

    #[test]
    fn a_mask_the_way_to_a_view_loses_is_marked() {
        let text = |mask: u32, sampler: bool| {
            [VIEWS, &format!("%n = and i32 %id, {mask}\n%h = call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 %n, i1 {sampler}, i1 false)\n%t = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %h, %dx.types.ResourceProperties props:11)\n"), &load("%x", "%t", "%low", 1), &word("%x0", "%x", 0), &store("0", "%x0"), "ret void"].concat()
        };
        assert_eq!(after(&text(0x07ff_ffff, false), "marks").1, [1]);
        assert_eq!([after(&text(0x03ff_ffff, false), "marks").1, after(&text(0x07ff_ffff, true), "marks").1], [[0], [0]]);
    }

    #[test]
    fn rays_that_are_never_in_use_together_share_an_object() {
        let query = |q: &str| format!("%{q} = call i32 @dx.op.allocateRayQuery(i32 178, i32 5)\n");
        let trace = |q: &str| format!("call void @dx.op.rayQuery_TraceRayInline(i32 179, i32 %{q}, i32 %low)\n");
        let ask = |q: &str, n: u32| format!("%{q}{n} = call i32 @dx.op.rayQuery_StateScalar.i32(i32 184, i32 %{q})\n{}", store("0", &format!("%{q}{n}")));
        let objects = |body: &[String]| count(&after(&[VIEWS, &query("a"), &query("b"), &body.concat(), "ret void"].concat(), "shared-rays").0, |p, i| p.op(i) == Some(dx::NEW_QUERY));
        assert_eq!(objects(&[trace("a"), ask("a", 1), trace("b"), ask("b", 1)]), 1);
        assert_eq!(objects(&[trace("a"), trace("b"), ask("a", 1), ask("b", 1)]), 2);
        // The second time round the first is asked behind the second.
        let round = ["br label %l\nl:\n".to_owned(), ask("a", 1), trace("b"), ask("b", 1), "%c = icmp eq i32 %b1, 3\nbr i1 %c, label %l, label %e\ne:\n".to_owned()];
        assert_eq!(objects(&[&[trace("a")][..], &round].concat()), 2);
    }

    #[test]
    fn all_of_them_together_keep_what_the_program_does() {
        let (p, _) = after(&arms_text(""), "all");
        assert!(p.metrics().instructions < program(&arms_text("")).metrics().instructions);
        // And a second time there is nothing left.
        assert_eq!(p.clone().run(Savings::ALL), None);
    }

    #[test]
    fn each_function_keeps_a_call() {
        let text = [VIEWS, "%m = call i32 @dx.op.binary.i32(i32 40, i32 %low, i32 300)
", &store("0", "%m"), "ret void"].concat();
        let (p, hits) = after(&text, "decided");
        // (Nobody asks for it any more.)
        assert_eq!((count(&p, |p, i| p.op(i) == Some(dx::UMIN)), hits), (1, vec![1]));
        let more = text.replace("ret void", &["%o = call i32 @dx.op.binary.i32(i32 40, i32 %id, i32 300)
", &store("4", "%o"), "ret void"].concat());
        assert_eq!(count(&after(&more, "decided").0, |p, i| p.op(i) == Some(dx::UMIN)), 1);
    }

    // Containers

    #[test]
    fn a_container_of_the_translators_form_is_read_and_written_as_it_was() {
        for pattern in ["cmp_zero", "cmp_two", "countbits", "firstbitlow", "mbcnt"] {
            let container = crate::ballots::tests::synthetic_pixel_container(pattern);
            let read = Read::of(&container).unwrap();
            assert!(read.program.sound() && metrics(&container).unwrap().instructions > 3, "{pattern}");
            assert_eq!(read.written().unwrap(), container);
            assert_eq!(optimise(&container, Savings::NONE), None);
            // A constant that was not there is there behind it, and all numbers move.
            let mut more = Read::of(&container).unwrap();
            let new = more.program.constant(32, 0x1234_5678).unwrap();
            let end = more.program.blocks[0].len() - 1;
            let id = more.program.fresh();
            more.program.blocks[0].insert(end, Inst { id: Some(id), code: code::BIN, args: vec![new, new], imm: vec![bin::ADD] });
            let more = more.written().unwrap();
            let again = Read::of(&more).unwrap();
            assert_eq!(again.program.int(again.program.base - 1), Some(0x1234_5678));
            if let Some(path) = Validator::default_path() {
                Validator::load(Some(&path)).unwrap().validate(&mut more.clone()).unwrap();
            }
        }
    }

    #[test]
    fn what_is_broken_or_of_another_form_stays() {
        let container = crate::ballots::tests::synthetic_pixel_container("mbcnt");
        for n in 0..container.len() {
            assert!(optimise(&container[..n], Savings::ALL).is_none());
            let mut broken = container.clone();
            broken[n] ^= 0x55;
            _ = optimise(&broken, Savings::ALL);
        }
        assert!(metrics(b"no container").is_none());
    }

    /// Every program of the pack `LARP_SSA_PACK` names (or each `LARP_SSA_STEP`th of them): with all passes each does what it did, and Microsoft's
    /// validator takes it. Says what each driver's list wins.
    #[test]
    #[ignore = "wants a render.pack in LARP_SSA_PACK"]
    fn the_programs_of_a_pack_stay_what_they_are() {
        use std::io::{Read as _, Seek, SeekFrom};
        let path = std::env::var_os("LARP_SSA_PACK").expect("LARP_SSA_PACK");
        let step = std::env::var("LARP_SSA_STEP").map_or(1, |n| n.parse().unwrap());
        let mut file = std::fs::File::open(&path).unwrap();
        let mut head = [0; 16];
        file.read_exact(&mut head).unwrap();
        let mut rows = vec![0; 56 * u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize];
        file.read_exact(&mut rows).unwrap();
        let word = |r: &[u8], at: usize| u64::from(u32::from_le_bytes(r[at..at + 4].try_into().unwrap()));
        let rows: Vec<&[u8]> = rows.chunks(56).step_by(step).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let drivers = [Driver::Nvidia, Driver::AmdWindows, Driver::AmdRadv, Driver::IntelArc];
        let lists: Vec<Savings> = drivers.map(Savings::of).into_iter().chain([Savings::ALL]).collect();
        let total = Mutex::new((vec![Report::NOTHING; lists.len()], [0usize; 3], Vec::<String>::new()));
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    let mut file = std::fs::File::open(&path).unwrap();
                    let mut validator = Validator::load(Some(&Validator::default_path().unwrap())).unwrap();
                    while let Some(r) = rows.get(next.fetch_add(1, Relaxed)) {
                        let name = format!("{:08x}{:08x} stage {} form {}", word(r, 4), word(r, 0), r[8], r[9]);
                        file.seek(SeekFrom::Start(word(r, 16) + (word(r, 20) << 32) + word(r, 48))).unwrap();
                        let mut code = vec![0; word(r, 12) as usize];
                        file.read_exact(&mut code).unwrap();
                        let Some(before) = Read::of(&code) else {
                            total.lock().unwrap().1[0] += 1;
                            continue;
                        };
                        let fine = validator.validate(&mut code.clone()).is_ok();
                        // (Lists that differ in what finds nothing make the same.)
                        let mut looked_at = HashSet::new();
                        for (n, &list) in lists.iter().enumerate() {
                            let made = optimise(&code, list);
                            let mut why = None;
                            if let Some((new, _)) = made.as_ref().filter(|m| looked_at.insert(blake3::hash(&m.0))) {
                                why = same(&before.program, &Read::of(new).expect(&name).program, 6).err();
                                why = why.or_else(|| validator.validate(&mut new.clone()).err().filter(|_| fine));
                            }
                            let mut total = total.lock().unwrap();
                            total.0[n].seen += 1;
                            made.iter().for_each(|m| total.0[n].add(&m.1));
                            total.1[1] += usize::from(fine);
                            total.2.extend(why.map(|why| format!("{name}, {}: {why}", list.names())));
                        }
                    }
                });
            }
        });
        let (reports, [other, fine, _], faults) = total.into_inner().unwrap();
        println!("{} programs, {other} of another form, {} taken by the validator as they were", rows.len(), fine / lists.len());
        let names = drivers.iter().map(|d| format!("{d:?}")).chain(["all".to_owned()]);
        names.zip(&reports).for_each(|(name, r)| println!("{name}: {r}"));
        faults.iter().take(40).for_each(|f| println!("{f}"));
        assert_eq!(faults.len(), 0);
    }
}
