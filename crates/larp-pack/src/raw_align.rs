//! Raw buffer loads of several words in our own programs say what divides their address, where that is proved (NVIDIA only).
//!
//! DXIL names with each `rawBufferLoad` an alignment. The HLSL compiler names one word for every `Load2` to `Load4`, and for a load that promises
//! no more NVIDIA's compiler may read word by word. The finding, and the rule for what may be promised, are EngineHook's (TR-335, "Reads of
//! several words say what divides their address"; `crates/enginehook-decompiler`, `write/dxil/emit/access.rs` and `tests/aligned.rs`;
//! GPL-3.0-or-later). This is written anew for finished DXIL of the compiler, which has abbreviated records and a digest of its own. It reads
//! `larp-shader`'s as well, but finds nothing there: the translator has said what can be proved itself (`emit/bitcode/load_vec.rs`).
//!
//! Three things have to be proved, and a load keeps what it has where one is not:
//!
//! * **The view starts on 16 bytes.** So do the raw views of the descriptor heap: D3D12 has `FirstElement` in units of 16 bytes for them, and the
//!   renderer rounds the title's start down and hands the program the rest as a number (`render/decode.rs`, `buffer`). A root view (`space1`)
//!   starts at any word and is left alone.
//! * **The offset is a multiple**, whatever the values it is made of ([`Bits`]). The number a view's start was rounded down by is read from
//!   memory or a root constant and is one of 0, 4, 8 and 12: a load that adds it has 4 and keeps it.
//! * **The load is a raw one** of 32-bit words, two to four of them.
//!
//! Nothing else of a program changes: a few constants are added and the numbers of the values behind them move up. A program is read and written
//! without a change first and has to come out as the same bytes, or it stays as it is.
//!
//! # What it is worth (RTX 4080, driver 621.14)
//!
//! The driver listens to the promise where a view is bound through a descriptor table (`space2` here): a loop of nothing but `Load4` takes 30 us
//! and not 105. Where the program names the view by its number in the heap (`ResourceDescriptorHeap`), or has it in the root signature, it does
//! not: the code it makes is the same to the byte. All loads raised here so far are of that kind, for every view of a table has its shift added
//! ([`Counts::table`] tells when that changes), so **on that driver this gains nothing by itself**. What would is a second version of a program for
//! views whose shift is nought.
//!
//! Whoever makes that: with 16 promised, a read that begins inside a view and ends behind it gives what lies in memory there, up to the next 16
//! bytes, and not nought as D3D12 has it. Seen on the same card, for views of tables. It has to be known that no such read counts, or that
//! the view ends on 16 bytes as well.
//!
//! `LARP_PACK_DXIL_ALIGN=0` turns it off.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use larp_shader::emit::container_digest;
use larp_shader::{Container, FourCC};

use crate::Card;
use bitcode::Item;

mod bitcode;
mod md5;
#[cfg(test)]
mod tests;

/// The switch.
pub const SWITCH: &str = "LARP_PACK_DXIL_ALIGN";

/// Programs the renderer knows by the digest of their bytes, which a change here would hide from it: the resolve of indirect light, whose empty
/// groups `render/recorder.rs` (`shipped_resolve`) does not start. That saves more than this could.
const KNOWN_BY_DIGEST: [u64; 1] = [0x34fb_51b8_a031_2e82];

/// Whether packs for `card` have it.
fn wanted(card: Card) -> bool {
    card.nvidia && asked(std::env::var(SWITCH).ok().as_deref())
}

/// What the value of [`SWITCH`] says: on, unless it is turned off.
fn asked(said: Option<&str>) -> bool {
    !said.is_some_and(|v| ["0", "off", "no", "none", "false"].contains(&v.trim().to_ascii_lowercase().as_str()))
}

/// How it is written, for a pack's recipe, and nothing where it does not run.
fn fingerprint(card: Card) -> Option<[u8; 32]> {
    wanted(card).then(|| {
        let mut all = blake3::Hasher::new();
        // (By lines: how a checkout ends them is nothing to the pass.)
        for line in [include_str!("raw_align.rs"), include_str!("raw_align/bitcode.rs"), include_str!("raw_align/md5.rs")].into_iter().flat_map(str::lines) {
            all.update(line.as_bytes()).update(b"\n");
        }
        *all.finalize().as_bytes()
    })
}

/// A line for each program of ours: a pack from before has these made again, and no others.
pub(crate) fn recipe(recipe: &mut String, card: Card) {
    let Some(version) = fingerprint(card) else { return };
    let version = u64::from_be_bytes(*version.first_chunk().expect("thirty-two are more"));
    for hash in crate::ours::digests(card.no_rays).into_keys().filter(|h| !KNOWN_BY_DIGEST.contains(h)) {
        recipe.push_str(&format!("\n{hash:016x} {version:016x}"));
    }
}

/// What the files of a pack that is being made have behind their names, so that one without the pass does not go on from them.
pub(crate) fn suffix(card: Card) -> String {
    fingerprint(card).map_or_else(String::new, |f| format!("+align-{:08x}", u32::from_be_bytes([f[0], f[1], f[2], f[3]])))
}

/// The choice for the card the process makes programs for.
static CHOSEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn choose(card: Card) {
    CHOSEN.store(wanted(card), Relaxed);
}

/// Our program `hash` with the pass, or as it is where that is off or finds nothing.
pub(crate) fn aligned(hash: u64, code: Vec<u8>) -> Vec<u8> {
    if !CHOSEN.load(Relaxed) || KNOWN_BY_DIGEST.contains(&hash) {
        return code;
    }
    let made = std::panic::catch_unwind(|| promise(&code)).ok().flatten();
    let mut total = TOTAL.lock().unwrap_or_else(|e| e.into_inner());
    let (counts, better) = made.map_or((None, None), |(counts, better)| (Some(counts), better));
    total.add(counts, better.is_some());
    better.unwrap_or(code)
}

static TOTAL: Mutex<Total> = Mutex::new(Total { seen: 0, unread: 0, changed: 0, loads: Counts::NOTHING });

/// What [`aligned`] has done since this was asked last. `None`: it saw no program.
pub(crate) fn take_total() -> Option<Total> {
    let total = std::mem::take(&mut *TOTAL.lock().unwrap_or_else(|e| e.into_inner()));
    (total.seen > 0).then_some(total)
}

/// Raw loads of two words and more in one program, or in many.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    /// Those that promise more than one word before the pass.
    pub before: usize,
    /// Those the pass raises to 8 and to 16, and among the latter those that had 8.
    pub to_8: usize,
    pub to_16: usize,
    pub from_8: usize,
    /// Of those that are raised, how many read a view bound through a table: the ones the driver makes other code of (see the top).
    pub table: usize,
    /// Those that stay: through a root view or one that is not known, and at an offset that is not proved.
    pub view: usize,
    pub offset: usize,
}

impl Counts {
    const NOTHING: Self = Self { all: 0, before: 0, to_8: 0, to_16: 0, from_8: 0, table: 0, view: 0, offset: 0 };

    pub fn add(&mut self, o: &Self) {
        self.all += o.all;
        self.before += o.before;
        self.to_8 += o.to_8;
        self.to_16 += o.to_16;
        self.from_8 += o.from_8;
        self.table += o.table;
        self.view += o.view;
        self.offset += o.offset;
    }

    pub fn raised(&self) -> usize {
        self.to_8 + self.to_16
    }
}

/// The same for the programs of a pack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub seen: usize,
    /// Programs that were not understood, byte for byte, and stayed.
    pub unread: usize,
    pub changed: usize,
    pub loads: Counts,
}

impl Total {
    pub fn add(&mut self, loads: Option<Counts>, changed: bool) {
        self.seen += 1;
        self.unread += usize::from(loads.is_none());
        self.changed += usize::from(changed);
        self.loads.add(&loads.unwrap_or_default());
    }
}

impl std::fmt::Display for Total {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Self { seen, unread, changed, loads }, raised) = (self, self.loads.raised());
        write!(f, "{changed} of {seen} programs changed, {unread} not read; raw loads of several words: {}, {raised} raised ", loads.all)?;
        write!(f, "({} to 8, {} to 16, of these {} from 8; {} of them through a table), {} above 4 before; ", loads.to_8, loads.to_16, loads.from_8, loads.table, loads.before)?;
        write!(f, "{} keep theirs for their view, {} for their offset", loads.view, loads.offset)
    }
}

/// What can be promised in the program of `container`, and the container that does if there is anything to raise. `None`: it is not understood,
/// or does not come out as it was where nothing is changed.
pub fn promise(container: &[u8]) -> Option<(Counts, Option<Vec<u8>>)> {
    let read = Read::of(container)?;
    let (counts, raised) = read.program()?.loads();
    let better = if raised.is_empty() { None } else { Some(read.with(&raised)?) };
    Some((counts, better))
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The container

/// A container with its program, as a tree.
struct Read<'c> {
    container: Container<'c>,
    /// All of the `DXIL` part before the bitcode.
    head: &'c [u8],
    top: Vec<Item>,
}

/// Flags of a `HASH` part: none, which says that the digest is of the bitcode.
const OF_BITCODE: [u8; 4] = [0; 4];

impl<'c> Read<'c> {
    fn of(bytes: &'c [u8]) -> Option<Self> {
        let container = Container::parse(bytes).ok()?;
        let (head, bitcode) = halves(container.part(FourCC::DXIL)?.data)?;
        // A digest that is not one of these bytes is not understood. (The translator leaves the part at nought.)
        if let Some(hash) = container.part(FourCC::HASH).map(|p| p.data)
            && hash.iter().any(|&b| b != 0)
            && (hash.get(..4)? != OF_BITCODE || hash.get(4..)? != md5::of(bitcode))
        {
            return None;
        }
        let read = Self { head, top: bitcode::read(bitcode)?, container };
        (read.written(&read.top)? == bytes).then_some(read)
    }

    /// The container with `top` for its program, its digests made anew.
    fn written(&self, top: &[Item]) -> Option<Vec<u8>> {
        let bitcode = bitcode::written(top)?;
        let mut dxil = [self.head, &bitcode].concat();
        dxil.resize(dxil.len().next_multiple_of(4), 0);
        let dwords = u32::try_from(dxil.len() / 4).ok()?;
        dxil[4..8].copy_from_slice(&dwords.to_le_bytes());
        dxil[20..24].copy_from_slice(&u32::try_from(bitcode.len()).ok()?.to_le_bytes());
        let digest = [&OF_BITCODE[..], &md5::of(&bitcode)].concat();
        let parts: Vec<([u8; 4], &[u8])> = self.container.parts.iter().map(|p| {
            let data = match p.fourcc {
                FourCC::DXIL => &dxil[..],
                FourCC::HASH if p.data.iter().any(|&b| b != 0) => &digest[..],
                _ => p.data,
            };
            (p.fourcc.0, data)
        }).collect();
        let first = 32 + 4 * parts.len();
        let total = first + parts.iter().map(|p| 8 + p.1.len()).sum::<usize>();
        let mut out = Vec::with_capacity(total);
        out.extend(b"DXBC");
        out.extend([0; 16]);
        [1, u32::try_from(total).ok()?, parts.len() as u32].iter().for_each(|n| out.extend(n.to_le_bytes()));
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
        Some(out)
    }
}

/// A `DXIL` part before its bitcode, and the bitcode.
fn halves(dxil: &[u8]) -> Option<(&[u8], &[u8])> {
    let word = |at: usize| Some(u32::from_le_bytes(*dxil.get(at..)?.first_chunk()?) as usize);
    if dxil.get(8..12)? != b"DXIL" {
        return None;
    }
    let start = 8usize.checked_add(word(16)?)?;
    Some((dxil.get(..start).filter(|h| h.len() >= 24)?, dxil.get(start..start.checked_add(word(20)?)?)?))
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The program

/// Blocks, and the records of them that matter here, by LLVM 3.7's numbers.
mod block {
    pub const MODULE: u64 = 8;
    pub const CONSTANTS: u64 = 11;
    pub const FUNCTION: u64 = 12;
    pub const SYMBOLS: u64 = 14;
    pub const METADATA: u64 = 15;
    pub const ATTACHED: u64 = 16;
    pub const TYPES: u64 = 17;
}

mod code {
    pub const DECLARE_BLOCKS: u64 = 1;
    pub const BIN: u64 = 2;
    pub const CAST: u64 = 3;
    pub const RET: u64 = 10;
    pub const BR: u64 = 11;
    pub const SWITCH: u64 = 12;
    pub const UNREACHABLE: u64 = 15;
    pub const PHI: u64 = 16;
    pub const ALLOCA: u64 = 19;
    pub const LOAD: u64 = 20;
    pub const EXTRACT: u64 = 26;
    pub const INSERT: u64 = 27;
    pub const CMP: u64 = 28;
    pub const SELECT: u64 = 29;
    pub const CALL: u64 = 34;
    pub const FENCE: u64 = 36;
    pub const RMW: u64 = 38;
    pub const GEP: u64 = 43;
    pub const STORE: u64 = 44;
    pub const SWAP: u64 = 46;

    pub const SET_TYPE: u64 = 1;
    pub const NULL: u64 = 2;
    pub const INTEGER: u64 = 4;
    pub const AGGREGATE: u64 = 7;
}

/// The operations of DXIL that are looked at.
mod dx {
    pub const IMAX: u64 = 37;
    pub const UMIN: u64 = 40;
    pub const IMAD: u64 = 48;
    pub const UMAD: u64 = 49;
    pub const UBFE: u64 = 52;
    pub const BFI: u64 = 53;
    pub const RAW_LOAD: u64 = 139;
    pub const ANNOTATE: u64 = 216;
    pub const BOUND_HANDLE: u64 = 217;
    pub const HEAP_HANDLE: u64 = 218;
    /// The kind of a raw buffer in the properties of a handle.
    pub const RAW: u64 = 11;
    /// The space of views that lie in tables of the descriptor heap (`emit::shader::PROMOTED_TABLE_SRV_SPACE`; root views have `space1`).
    pub const TABLES: u64 = 2;
}

type Value = u32;

#[derive(Clone, Debug, PartialEq)]
enum Ty {
    Int(u32),
    Void,
    /// With the type it returns and how many it takes.
    Function(u64, usize),
    Else,
}

/// What a value below the instructions is.
#[derive(Clone, Debug, PartialEq)]
enum Fixed {
    Function { ty: u64 },
    /// An integer: its type's width, and its value in that.
    Int(u32, u64),
    Set(Vec<Value>),
    Null,
    Else,
}

/// An instruction, with the operands that are values taken out of its record.
struct Inst {
    code: u64,
    /// Each operand that is a value: where in the record it stands, and which it is.
    args: Vec<(usize, Value)>,
    /// The record, for all else.
    ops: Vec<u64>,
    id: Option<Value>,
    /// Where the record stands in the function's block.
    at: usize,
}

struct Program {
    types: Vec<Ty>,
    fixed: Vec<Fixed>,
    names: HashMap<Value, String>,
    insts: Vec<Inst>,
    /// Of each value that is an instruction's, which.
    of: HashMap<Value, usize>,
}

/// How a program names a view of the descriptor heap.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// By its number in the heap.
    Heap,
    /// By a register of a table.
    Table,
}

/// A load to change: the record in the function's block, the operand in it, and what it may say.
struct Raise {
    at: usize,
    operand: usize,
    says: u64,
}

fn inside(items: &[Item], which: u64) -> impl Iterator<Item = (usize, &Vec<Item>)> {
    items.iter().enumerate().filter_map(move |(at, i)| match i {
        Item::Block { id, items, .. } if *id == which => Some((at, items)),
        _ => None,
    })
}

/// The one block `which` of `items`; `Some(None)`: there is none. `None`: there are several.
fn only(items: &[Item], which: u64) -> Option<Option<(usize, &Vec<Item>)>> {
    let mut all = inside(items, which);
    let first = all.next();
    all.next().is_none().then_some(first)
}

/// Where the constants end that the instructions are numbered behind.
enum Last {
    Module(usize),
    Function(usize),
}

/// What a module is made of, by places in its tree.
struct Layout<'t> {
    module_at: usize,
    module: &'t [Item],
    function_at: usize,
    function: &'t [Item],
    last: Last,
}

impl<'t> Layout<'t> {
    /// A module with one function that has code.
    fn of(top: &'t [Item]) -> Option<Self> {
        let (module_at, module) = only(top, block::MODULE)??;
        let (function_at, function) = only(module, block::FUNCTION)??;
        let last = match (only(function, block::CONSTANTS)?, only(module, block::CONSTANTS)?) {
            (Some((at, _)), _) => Last::Function(at),
            (None, Some((at, _))) => Last::Module(at),
            (None, None) => return None,
        };
        Some(Self { module_at, module, function_at, function, last })
    }
}

impl Program {
    fn of(layout: &Layout) -> Option<Self> {
        let mut p = Self { types: Vec::new(), fixed: Vec::new(), names: HashMap::new(), insts: Vec::new(), of: HashMap::new() };
        for item in only(layout.module, block::TYPES)??.1 {
            p.types.extend(match item {
                Item::Define(_) => None,
                Item::Record { code, ops, .. } => match code {
                    // How many there are, and the name of the next.
                    1 | 19 => None,
                    2 => Some(Ty::Void),
                    7 => Some(Ty::Int(u32::try_from(*ops.first()?).ok().filter(|w| (1..=64).contains(w))?)),
                    21 => Some(Ty::Function(*ops.get(1)?, ops.len() - 2)),
                    3..=6 | 8 | 10..=18 | 20 => Some(Ty::Else),
                    _ => return None,
                },
                Item::Block { .. } => return None,
            });
        }
        // Globals, functions and aliases are numbered as they come, and the constants behind them.
        let mut bodies = Vec::new();
        for item in layout.module {
            let Item::Record { code, ops, .. } = item else { continue };
            match code {
                7 | 9 | 14 => p.fixed.push(Fixed::Else),
                8 => {
                    let ty = *ops.first()?;
                    if *ops.get(2)? == 0 {
                        bodies.push(ty);
                    }
                    p.fixed.push(Fixed::Function { ty });
                }
                _ => {}
            }
        }
        if let Some((_, items)) = only(layout.module, block::CONSTANTS)? {
            p.constants(items)?;
        }
        let &[body] = &bodies[..] else { return None };
        let Ty::Function(_, takes) = p.types.get(body as usize)? else { return None };
        p.fixed.extend((0..*takes).map(|_| Fixed::Else));
        if let Some((_, items)) = only(layout.function, block::CONSTANTS)? {
            p.constants(items)?;
        }
        for (_, items) in inside(layout.module, block::SYMBOLS) {
            for item in items {
                let Item::Record { code: 1, ops, .. } = item else { continue };
                let (value, name) = ops.split_first()?;
                p.names.insert(Value::try_from(*value).ok()?, name.iter().map(|&b| b as u8 as char).collect());
            }
        }
        p.instructions(layout.function)?;
        Some(p)
    }

    fn constants(&mut self, items: &[Item]) -> Option<()> {
        let mut ty = None;
        for item in items {
            let Item::Record { code, ops, .. } = item else {
                if matches!(item, Item::Define(_)) { continue } else { return None }
            };
            let width = ty.and_then(|t: usize| match self.types.get(t) { Some(Ty::Int(w)) => Some(*w), _ => None });
            self.fixed.push(match (*code, width) {
                (code::SET_TYPE, _) => {
                    ty = Some(usize::try_from(*ops.first()?).ok()?);
                    continue;
                }
                (code::NULL, Some(w)) => Fixed::Int(w, 0),
                (code::NULL, None) => Fixed::Null,
                (code::INTEGER, Some(w)) => {
                    let v = *ops.first()?;
                    let value = if v & 1 == 0 { v >> 1 } else { (v >> 1).wrapping_neg() };
                    Fixed::Int(w, value & mask(w))
                }
                (code::AGGREGATE, _) => Fixed::Set(ops.iter().map(|&v| Value::try_from(v).ok()).collect::<Option<_>>()?),
                _ => Fixed::Else,
            });
        }
        Some(())
    }

    fn instructions(&mut self, items: &[Item]) -> Option<()> {
        let base = Value::try_from(self.fixed.len()).ok()?;
        let mut next = base;
        for (at, item) in items.iter().enumerate() {
            let (code, ops) = match item {
                Item::Record { code: code::DECLARE_BLOCKS, .. } => continue,
                Item::Record { code, ops, .. } => (*code, ops),
                // (Of the blocks in a function, those whose numbers are seen to: [`moved`].)
                Item::Block { id: block::CONSTANTS | block::SYMBOLS | block::METADATA | block::ATTACHED, .. } => continue,
                _ => return None,
            };
            let args = values(code, ops, next)?;
            let gives = match code {
                code::CALL => {
                    let Ty::Function(back, _) = self.types.get(usize::try_from(*ops.get(2)?).ok()?)? else { return None };
                    *self.types.get(usize::try_from(*back).ok()?)? != Ty::Void
                }
                code::RET | code::BR | code::SWITCH | code::UNREACHABLE | code::FENCE | code::STORE => false,
                _ => true,
            };
            let id = gives.then_some(next);
            if let Some(id) = id {
                self.of.insert(id, self.insts.len());
                next += 1;
            }
            self.insts.push(Inst { code, args, ops: ops.clone(), id, at });
        }
        // (A value nobody makes would be a record misread.)
        self.insts.iter().flat_map(|i| &i.args).all(|a| a.1 < next).then_some(())
    }

    fn int(&self, v: Value) -> Option<u64> {
        match self.fixed.get(v as usize)? {
            Fixed::Int(_, n) => Some(*n),
            _ => None,
        }
    }

    /// The operation of DXIL a call is, and its operands behind that.
    fn dxil<'i>(&self, inst: &'i Inst) -> Option<(u64, &str, &'i [(usize, Value)])> {
        let [(_, function), (_, op), rest @ ..] = &inst.args[..] else { return None };
        let Fixed::Function { ty } = self.fixed.get(*function as usize)? else { return None };
        let name = self.names.get(function).filter(|_| inst.code == code::CALL && inst.ops.get(2) == Some(ty))?;
        Some((self.int(*op)?, name.strip_prefix("dx.op.")?, rest))
    }

    fn made(&self, v: Value) -> Option<&Inst> {
        self.of.get(&v).map(|&i| &self.insts[i])
    }

    /// How a raw view that starts on 16 bytes is reached. `None`: `handle` is no such view, or it is not known.
    fn starts_on_16(&self, handle: Value) -> Option<Way> {
        let (dx::ANNOTATE, _, [(_, from), (_, properties)]) = self.dxil(self.made(handle)?)? else { return None };
        let Fixed::Set(set) = self.fixed.get(*properties as usize)? else { return None };
        (self.int(*set.first()?)? & 0xff == dx::RAW).then_some(())?;
        match self.dxil(self.made(*from)?)? {
            (dx::HEAP_HANDLE, "createHandleFromHeap", [_, (_, sampler), _]) => (self.int(*sampler)? == 0).then_some(Way::Heap),
            (dx::BOUND_HANDLE, "createHandleFromBinding", [(_, bind), ..]) => {
                let Fixed::Set(set) = self.fixed.get(*bind as usize)? else { return None };
                (self.int(*set.get(2)?)? == dx::TABLES).then_some(Way::Table)
            }
            _ => None,
        }
    }

    /// Counts the raw loads of several words, and finds those that may say more.
    fn loads(&self) -> (Counts, Vec<Raise>) {
        let (mut counts, mut out, mut facts) = (Counts::default(), Vec::new(), None);
        for inst in &self.insts {
            let Some((dx::RAW_LOAD, "rawBufferLoad.f32" | "rawBufferLoad.i32", args)) = self.dxil(inst) else { continue };
            let &[(_, handle), (_, offset), _, (_, words), (operand, says)] = args else { continue };
            let most = match self.int(words) {
                Some(0b11) => 8,
                Some(0b111 | 0b1111) => 16,
                _ => continue,
            };
            let Some(says) = self.int(says) else { continue };
            counts.all += 1;
            counts.before += usize::from(says > 4);
            if says < 4 || says >= most {
                continue;
            }
            let Some(way) = self.starts_on_16(handle) else {
                counts.view += 1;
                continue;
            };
            let facts: &Vec<Option<Bits>> = facts.get_or_insert_with(|| self.facts());
            let proved = self.fact(facts, offset).map_or(1, |b| 1 << b.low_zeros().min(4)).min(most);
            if proved <= says {
                counts.offset += 1;
                continue;
            }
            *if proved == 8 { &mut counts.to_8 } else { &mut counts.to_16 } += 1;
            counts.from_8 += usize::from(says == 8);
            counts.table += usize::from(way == Way::Table);
            out.push(Raise { at: inst.at, operand, says: proved });
        }
        (counts, out)
    }

    fn fact(&self, facts: &[Option<Bits>], v: Value) -> Option<Bits> {
        match self.fixed.get(v as usize) {
            Some(Fixed::Int(w, n)) => Some(Bits { known: mask(*w), value: *n }),
            Some(_) => Some(Bits::NOTHING),
            None => facts[*self.of.get(&v)?],
        }
    }

    /// What is known of each instruction's value. Every one begins as not reached (`None`) and only ever loses what is known, so a value that goes
    /// round a loop has in the end what holds for all rounds.
    fn facts(&self) -> Vec<Option<Bits>> {
        let mut facts = vec![None; self.insts.len()];
        loop {
            let mut changed = false;
            for (i, inst) in self.insts.iter().enumerate().filter(|(_, inst)| inst.id.is_some()) {
                let new = match (facts[i], self.result(inst, &facts)) {
                    (Some(old), Some(new)) => Some(Bits::either(old, new)),
                    (old, new) => old.or(new),
                };
                changed |= new != facts[i];
                facts[i] = new;
            }
            if !changed {
                return facts;
            }
        }
    }

    /// What is known of `inst` when that is known of its operands; `None` as long as one it needs is not reached.
    fn result(&self, inst: &Inst, facts: &[Option<Bits>]) -> Option<Bits> {
        let of = |n: usize| inst.args.get(n).map_or(Some(Bits::NOTHING), |a| self.fact(facts, a.1));
        // (Those that are not reached yet are looked at again.)
        let any = |from: &[(usize, Value)]| from.iter().filter_map(|a| self.fact(facts, a.1)).reduce(Bits::either);
        let amount = |v: Value| self.int(v).filter(|&n| n < 32).map(|n| n as u32);
        match inst.code {
            code::BIN => {
                // (Only 32 bits: an offset is never of another width, and a shift by more than the width is nothing to rely on.)
                let [_, (at, by)] = inst.args[..] else { return Some(Bits::NOTHING) };
                let (a, b) = (of(0)?, of(1)?);
                Some(match inst.ops.get(at + 1)? {
                    0 => a.sum(b, u64::wrapping_add),
                    1 => a.sum(b, u64::wrapping_sub),
                    2 => a.times(b),
                    5 if b.single().is_some_and(u64::is_power_of_two) => a.and(Bits { known: mask(32), value: b.single()? - 1 }),
                    3 if b.single().is_some_and(u64::is_power_of_two) => a.right(b.single()?.trailing_zeros()),
                    7 => amount(by).map_or(Bits::zeros(a.low_zeros()), |n| a.left(n)),
                    8 => amount(by).map_or(Bits::NOTHING, |n| a.right(n)),
                    10 => a.and(b),
                    11 => a.or(b),
                    12 => a.xor(b),
                    _ => Bits::NOTHING,
                })
            }
            code::PHI | code::SELECT => {
                // (The last operand of a choice is what it goes by.)
                let from = if inst.code == code::PHI { &inst.args[..] } else { &inst.args[..2] };
                any(from)
            }
            code::CALL => match self.dxil(inst) {
                Some((dx::IMAX..=dx::UMIN, "binary.i32", args)) => any(args),
                Some((dx::IMAD | dx::UMAD, "tertiary.i32", [_, _, _])) => Some(of(2)?.times(of(3)?).sum(of(4)?, u64::wrapping_add)),
                Some((dx::UBFE, "tertiary.i32", [(_, width), (_, from), _])) => Some(match (amount(*width), amount(*from)) {
                    (Some(width), Some(from)) => of(4)?.right(from).and(Bits { known: mask(32), value: mask(width) }),
                    _ => Bits::NOTHING,
                }),
                Some((dx::BFI, "quaternary.i32", [(_, width), (_, to), _, _])) => Some(match (amount(*width), amount(*to)) {
                    (Some(width), Some(to)) => {
                        let over = mask(width) << to & mask(32);
                        let only = |bits: Bits, value: u64| bits.and(Bits { known: mask(32), value });
                        only(of(4)?.left(to), over).or(only(of(5)?, !over & mask(32)))
                    }
                    _ => Bits::NOTHING,
                }),
                _ => Some(Bits::NOTHING),
            },
            _ => Some(Bits::NOTHING),
        }
    }
}

/// The ones of `n` bits, 64 at the most.
fn mask(n: u32) -> u64 {
    if n >= 64 { u64::MAX } else { (1 << n) - 1 }
}

/// What is known of an integer of 32 bits: which of its bits are the same in every case, and what they are. Of one of another width nothing is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bits {
    known: u64,
    value: u64,
}

impl Bits {
    const NOTHING: Self = Self { known: 0, value: 0 };

    fn zeros(n: u32) -> Self {
        Self { known: mask(n.min(32)), value: 0 }
    }

    /// How many bits are known from the lowest up.
    fn low(self) -> u32 {
        self.known.trailing_ones().min(32)
    }

    fn low_zeros(self) -> u32 {
        (self.known & !self.value).trailing_ones().min(32)
    }

    /// Its value, where that is all known.
    fn single(self) -> Option<u64> {
        (self.known & mask(32) == mask(32)).then_some(self.value & mask(32))
    }

    /// It is the one or the other.
    fn either(self, o: Self) -> Self {
        let known = self.known & o.known & !(self.value ^ o.value);
        Self { known, value: self.value & known }
    }

    /// (The lowest bits of a sum come from the lowest of both alone, and it wraps at a power of two.)
    fn sum(self, o: Self, how: fn(u64, u64) -> u64) -> Self {
        let known = mask(self.low().min(o.low()));
        Self { known, value: how(self.value, o.value) & known }
    }

    /// With `a + x << n` and `b + y << m` for the two: `ab + (ay << m) + (bx << n) + (xy << n + m)`.
    fn times(self, o: Self) -> Self {
        let (n, m) = (self.low(), o.low());
        let (a, b) = (self.value & mask(n), o.value & mask(m));
        let zeros = |v: u64| if v == 0 { 32 } else { v.trailing_zeros() };
        let of = |bits: u32, by: u64| if bits == 32 { 32 } else { bits + zeros(by) };
        let cross = if n == 32 || m == 32 { 32 } else { n + m };
        let known = mask(of(m, a).min(of(n, b)).min(cross).min(32));
        Self { known, value: a.wrapping_mul(b) & known }
    }

    fn left(self, n: u32) -> Self {
        Self { known: (self.known << n | mask(n)) & mask(32), value: self.value << n & mask(32) }
    }

    fn right(self, n: u32) -> Self {
        let above = mask(32) & !(mask(32) >> n);
        Self { known: (self.known & mask(32)) >> n | above, value: (self.value & mask(32)) >> n }
    }

    fn and(self, o: Self) -> Self {
        let known = self.known & o.known | self.known & !self.value | o.known & !o.value;
        Self { known, value: self.value & o.value & known }
    }

    fn or(self, o: Self) -> Self {
        let known = self.known & o.known | self.known & self.value | o.known & o.value;
        Self { known, value: (self.value | o.value) & known }
    }

    fn xor(self, o: Self) -> Self {
        let known = self.known & o.known;
        Self { known, value: (self.value ^ o.value) & known }
    }
}

/// The operands of a record that are values, for the instruction with number `next`: where each stands, and which it is. They are written as how
/// far back they are. One that is not made yet has its type behind it where the reader could not know that otherwise. `None`: a record that is
/// not known, or is not used up by what it should have.
fn values(code: u64, ops: &[u64], next: Value) -> Option<Vec<(usize, Value)>> {
    let mut out = Vec::new();
    let back = |at: usize| Some(next.wrapping_sub(u32::try_from(*ops.get(at)?).ok()?));
    // The value at `at`, with its type behind it where it comes later, and where the next operand stands.
    let typed = |out: &mut Vec<(usize, Value)>, at: usize| {
        let v = back(at)?;
        out.push((at, v));
        Some(at + 1 + usize::from(v >= next))
    };
    let plain = |out: &mut Vec<(usize, Value)>, at: usize| {
        out.push((at, back(at)?));
        Some(at + 1)
    };
    let end = match code {
        code::BIN => {
            let at = typed(&mut out, 0)?;
            let at = plain(&mut out, at)? + 1;
            // (Flags, where it has any.)
            at.max(ops.len().min(at + 1))
        }
        code::CAST | code::LOAD => typed(&mut out, 0)? + if code == code::CAST { 2 } else { 3 },
        code::RET if ops.is_empty() => 0,
        code::RET => typed(&mut out, 0)?,
        code::BR if ops.len() == 1 => 1,
        code::BR => plain(&mut out, 2)?,
        // (The values it compares with are constants, by their own numbers, which do not move.)
        code::SWITCH => {
            plain(&mut out, 1)?;
            if ops.len() < 3 || ops.len().is_multiple_of(2) || ops[3..].iter().step_by(2).any(|&v| v >= next.into()) {
                return None;
            }
            ops.len()
        }
        code::UNREACHABLE => 0,
        code::PHI => {
            if ops.len().is_multiple_of(2) {
                return None;
            }
            for at in (1..ops.len()).step_by(2) {
                let far = u32::try_from(ops[at] >> 1).ok()?;
                out.push((at, if ops[at] & 1 == 0 { next.checked_sub(far)? } else { next.checked_add(far)? }));
            }
            ops.len()
        }
        // (How many it makes room for is a constant by its own number.)
        code::ALLOCA => 4,
        code::EXTRACT => {
            let at = typed(&mut out, 0)?;
            ops.len().max(at + 1)
        }
        code::INSERT => {
            let at = typed(&mut out, 0)?;
            let at = typed(&mut out, at)?;
            ops.len().max(at + 1)
        }
        code::CMP => {
            let at = typed(&mut out, 0)?;
            let at = plain(&mut out, at)? + 1;
            at.max(ops.len().min(at + 1))
        }
        code::SELECT => {
            let at = typed(&mut out, 0)?;
            let at = plain(&mut out, at)?;
            typed(&mut out, at)?
        }
        // Attributes, flags (bit 15: the type of the function stands there), that type, the function, what it takes. (Of a function that takes what
        // it likes each would have a type too; DXIL has none.)
        code::CALL => {
            if ops.get(1)? >> 15 & 1 == 0 {
                return None;
            }
            let mut at = typed(&mut out, 3)?;
            while at < ops.len() {
                at = plain(&mut out, at)?;
            }
            at
        }
        code::FENCE => 2,
        code::RMW => {
            let at = typed(&mut out, 0)?;
            plain(&mut out, at)? + 4
        }
        code::GEP => {
            let mut at = 2;
            while at < ops.len() {
                at = typed(&mut out, at)?;
            }
            at
        }
        code::STORE => {
            let at = typed(&mut out, 0)?;
            typed(&mut out, at)? + 2
        }
        code::SWAP => {
            let at = typed(&mut out, 0)?;
            let at = typed(&mut out, at)?;
            plain(&mut out, at)? + 5
        }
        _ => return None,
    };
    (end == ops.len()).then_some(out)
}

// ---------------------------------------------------------------------------------------------------------------------------------------------
// The change

impl Read<'_> {
    fn program(&self) -> Option<Program> {
        Program::of(&Layout::of(&self.top)?)
    }

    /// The container where the loads of `raised` say what they may.
    fn with(&self, raised: &[Raise]) -> Option<Vec<u8>> {
        let layout = Layout::of(&self.top)?;
        let program = Program::of(&layout)?;
        let first = Value::try_from(program.fixed.len()).ok()?;
        // The numbers there are, and those to add behind the last constant.
        let (mut new, mut says) = (Vec::new(), HashMap::new());
        for raise in raised {
            says.entry(raise.says).or_insert_with(|| {
                program.fixed.iter().position(|f| *f == Fixed::Int(32, raise.says)).map_or_else(|| {
                    new.push(raise.says);
                    first + new.len() as Value - 1
                }, |at| at as Value)
            });
        }
        let word = program.types.iter().position(|t| *t == Ty::Int(32))? as u64;
        let more = new.len() as Value;
        let mut function = layout.function.to_vec();
        if more > 0 {
            moved(&mut function, &program, first, more)?;
        }
        let places: HashMap<usize, &Inst> = program.insts.iter().map(|i| (i.at, i)).collect();
        for raise in raised {
            // (A load always makes a value, so the number it counts back from is its own.)
            let own = places.get(&raise.at)?.id? + more;
            let Item::Record { ops, .. } = &mut function[raise.at] else { return None };
            *ops.get_mut(raise.operand)? = own.checked_sub(says[&raise.says])?.into();
        }
        let mut module = layout.module.to_vec();
        let constants = match layout.last {
            Last::Function(at) => &mut function[at],
            Last::Module(at) => &mut module[at],
        };
        if let Item::Block { items, .. } = constants
            && more > 0
        {
            items.push(Item::plain(code::SET_TYPE, vec![word]));
            items.extend(new.iter().map(|n| Item::plain(code::INTEGER, vec![n << 1])));
        }
        let Item::Block { items, .. } = &mut module[layout.function_at] else { return None };
        *items = function;
        let mut top = self.top.clone();
        let Item::Block { items, .. } = &mut top[layout.module_at] else { return None };
        *items = module;
        let out = self.written(&top)?;
        // What came out has to be read as the same program, with these loads and no others changed.
        same(&program, &Read::of(&out)?.program()?, first, more, raised).then_some(out)
    }
}

/// Makes room for `more` values at `first`: every number of an instruction's value from there on goes up. Written as how far back it is, one below
/// gets further away, and one above stays as far.
fn moved(function: &mut [Item], program: &Program, first: Value, more: Value) -> Option<()> {
    for inst in &program.insts {
        let Item::Record { ops, .. } = &mut function[inst.at] else { return None };
        for &(at, _) in inst.args.iter().filter(|a| a.1 < first) {
            ops[at] += u64::from(more) << u32::from(inst.code == code::PHI);
        }
    }
    for item in function {
        let Item::Block { id, items, .. } = item else { continue };
        for item in items {
            match (*id, item) {
                (block::CONSTANTS | block::ATTACHED, _) | (_, Item::Define(_)) => {}
                // A name of a value; one of a block has the block's number.
                (block::SYMBOLS, Item::Record { code: 1, ops, .. }) => up(ops.first_mut()?, first, more),
                (block::SYMBOLS, Item::Record { code: 2, .. }) => {}
                // A value of the function that the metadata speaks of: its type, and its number.
                (block::METADATA, Item::Record { code: 2, ops, .. }) => up(ops.get_mut(1)?, first, more),
                _ => return None,
            }
        }
    }
    Some(())
}

fn up(v: &mut u64, first: Value, more: Value) {
    if *v >= first.into() {
        *v += u64::from(more);
    }
}

/// Whether `new` is `old` with `more` constants in front of number `first`, and another promise in the loads of `raised` and nowhere else.
fn same(old: &Program, new: &Program, first: Value, more: Value, raised: &[Raise]) -> bool {
    let to = |v: Value| if v >= first { v + more } else { v };
    let raised: HashMap<usize, &Raise> = raised.iter().map(|r| (r.at, r)).collect();
    old.types == new.types
        && old.names == new.names
        && old.fixed[..] == new.fixed[..first as usize]
        && new.fixed.len() == (first + more) as usize
        && old.insts.len() == new.insts.len()
        && old.insts.iter().zip(&new.insts).all(|(a, b)| {
            let raise = raised.get(&a.at);
            let values = a.args.len() == b.args.len()
                && a.args.iter().zip(&b.args).all(|(&(at, v), &(there, w))| {
                    at == there
                        && match raise {
                            Some(r) if r.operand == at => new.int(w) == Some(r.says) && old.int(v).is_some_and(|n| n < r.says),
                            _ => w == to(v),
                        }
                });
            let is_value = |at: usize| a.args.iter().any(|x| x.0 == at);
            let rest = a.ops.len() == b.ops.len() && (0..a.ops.len()).all(|at| is_value(at) || a.ops[at] == b.ops[at]);
            (a.code, a.at, a.id.map(to)) == (b.code, b.at, b.id) && values && rest
        })
}
