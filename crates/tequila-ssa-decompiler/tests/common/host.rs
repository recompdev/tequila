// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The host the tool writes for: where the native D3D12 back end of the game
//! host binds what a program reads. Registers are the title's root slots, so
//! no root signature is needed to know them.

use tequila_ssa_decompiler::clean::{Bound, Class, Clean, Resource, Sampler, Shape};
use tequila_ssa_decompiler::engine::AMD_GROUP_BLOCK;
use tequila_ssa_decompiler::savings::Savings;
use tequila_ssa_decompiler::engine::layout::UNKNOWN_ZERO;
use tequila_ssa_decompiler::write::dxil::{Faults, HitPoints, Host, Options, Place, Register, SceneWord, Slot, StartWords, Table, UnknownZero, Waves};
use tequila_ssa_decompiler::write::pc_forms::{Forms, least_samplers};

/// Root views: `b`, `t` or `u<slot>`.
const ROOT_VIEWS: u32 = 1;
/// Root constants: `b<slot>`, the title's words.
const ROOT_CONSTANTS: u32 = 2;
/// Tables: `b<slot>`, one word, the table's byte offset in its heap.
const TABLES: u32 = 3;
/// Constant views at a fixed entry of the table of slot `s`: `b<entry>` in the
/// space `TABLE_CONSTANTS + s`.
const TABLE_CONSTANTS: u32 = 0x100;
const TABLE_CONSTANTS_LAST: u32 = 0xFFFF;
/// One word for each view slot, behind a root view of its own.
const VIEW_WORDS: Register = Register { space: ROOT_VIEWS, index: 255 };
/// The word of a slot that holds a scene.
const SCENE: u32 = 0xC000_0000;
/// Words, and bytes, of a view descriptor of the console.
const VIEW_DWORDS: u32 = 8;
const VIEW_SHIFT: u32 = 5;

/// Words, and bytes, of a sampler of the console.
const SAMPLER_DWORDS: u32 = 4;
const SAMPLER_SHIFT: u32 = 4;
/// The heap's first slot behind the title's own samplers: those that programs
/// hold themselves.
const OWN_SAMPLERS: u32 = 1024;

/// The product's own card: AMD, with the forms that are right on every card.
pub const OPTIONS: Options = Options {
    forms: Forms { divide_by_reciprocal: true },
    waves: Waves { least: 32, most: 64, name_32: true },
    fused_by_name: false,
    gathers_atomics: true,
    masks_same_number: true,
    group_block: Some(AMD_GROUP_BLOCK),
    threads_in_quads: true,
    threads_in_line: true,
    quads_in_line: true,
    wave_held: true,
    faults: Faults::NONE,
    savings: Savings::ALL,
};

/// The samplers that `p` holds itself, in the order of its resources, and behind
/// them those the writer may ask for in their place.
pub fn own_samplers(p: &Clean) -> Vec<Sampler> {
    let mut all: Vec<Sampler> = Vec::new();
    let own = p.resources.iter().filter_map(|r| if let Bound::Fixed(s) = r.bound { Some(s) } else { None });
    for s in own.chain(least_samplers(p)) {
        if !all.contains(&s) {
            all.push(s);
        }
    }
    all
}

#[derive(Debug, Clone)]
pub struct Engine {
    /// The last slot of the view heap, a null view.
    pub last_view: u32,
    /// No table ends outside its heap.
    pub whole_tables: bool,
    /// Buffer views start on 16 bytes, and the rest is in the view's word.
    pub starts_on_16: bool,
    /// The samplers that have a slot behind the title's, in order.
    pub samplers: Vec<Sampler>,
    /// The word of the slots' words that has the slot of the deformed points;
    /// the next one has that of the strands.
    pub points: u32,
}

impl Default for Engine {
    fn default() -> Self {
        Engine { last_view: (1 << 21) - 1, starts_on_16: true, whole_tables: true, samplers: Vec::new(), points: 3 << 21 }
    }
}

impl Engine {
    /// The same with a slot for each of [`own_samplers`].
    pub fn with_samplers(mut self, p: &Clean) -> Self {
        for s in own_samplers(p) {
            if !self.samplers.contains(&s) {
                self.samplers.push(s);
            }
        }
        self
    }

    /// A slot of the sampler heap.
    fn sampler(table: Option<Table>, entry: u32) -> Place {
        Place::Slot(Slot { table, entry, last: OWN_SAMPLERS - 1, start: None, scene: None, element: None, texels: None })
    }

    fn slot(&self, r: &Resource, table: Option<Table>, entry: u32) -> Slot {
        let raw = matches!(r.class, Class::Read | Class::Write) && matches!(r.shape, Shape::Bytes | Shape::Structured { .. });
        // The host refuses a raw view, one of whole 16-byte elements and one
        // of the engine's own heap slots that starts off 16 bytes.
        let may_start_off = match r.shape {
            Shape::Structured { stride } => table.is_some() && (stride == 0 || !stride.is_multiple_of(16)),
            _ => false,
        };
        let start = StartWords { words: VIEW_WORDS, shift: 26, mask: 15 };
        Slot {
            table,
            entry,
            last: self.last_view,
            start: (raw && may_start_off && self.starts_on_16).then_some(start),
            scene: (r.shape == Shape::Scene).then_some(SceneWord { words: VIEW_WORDS, word: SCENE }),
            element: (r.shape == Shape::Structured { stride: 0 }).then_some(StartWords { shift: 0, mask: (1 << 26) - 1, ..start }),
            texels: (table.is_some() && r.class == Class::Write && r.shape == Shape::Structured { stride: 4 })
                .then_some(StartWords { shift: 31, mask: 1, ..start }),
        }
    }
}

impl Host for Engine {
    fn views_start_on(&self) -> u32 {
        if self.starts_on_16 { 16 } else { 4 }
    }

    fn hit_points(&self) -> Option<HitPoints> {
        Some(HitPoints { words: VIEW_WORDS, deformed: self.points, strands: self.points + 1 })
    }

    fn unknown_zero(&self) -> Option<UnknownZero> {
        Some(UNKNOWN_ZERO)
    }

    fn root_constants(&self, slot: u8) -> Register {
        Register { space: ROOT_CONSTANTS, index: slot.into() }
    }

    fn place(&self, r: &Resource, chosen: bool) -> Result<Place, &'static str> {
        match r.bound {
            Bound::Root { slot } => Ok(Place::Register(Register { space: ROOT_VIEWS, index: slot.into() })),
            Bound::Fixed(s) => match self.samplers.iter().position(|have| *have == s) {
                Some(n) => {
                    let entry = OWN_SAMPLERS + n as u32;
                    Ok(Place::Slot(Slot { table: None, entry, last: entry, start: None, scene: None, element: None, texels: None }))
                }
                None => Err("a sampler of the program that has no slot"),
            },
            Bound::Heap if r.class == Class::Sampler => Ok(Self::sampler(None, 0)),
            Bound::Table { slot, dword, .. } if r.class == Class::Sampler => {
                if !dword.is_multiple_of(SAMPLER_DWORDS) {
                    return Err("a sampler between two entries of its table");
                }
                let word = Register { space: TABLES, index: slot.into() };
                Ok(Self::sampler(Some(Table { word, shift: SAMPLER_SHIFT, whole: self.whole_tables }), dword / SAMPLER_DWORDS))
            }
            Bound::Heap => Ok(Place::Slot(self.slot(r, None, 0))),
            Bound::Table { slot, dword, .. } if dword.is_multiple_of(VIEW_DWORDS) => {
                let entry = dword / VIEW_DWORDS;
                if r.class == Class::Constants && !chosen && entry <= TABLE_CONSTANTS_LAST {
                    return Ok(Place::Register(Register { space: TABLE_CONSTANTS + u32::from(slot), index: entry }));
                }
                let word = Register { space: TABLES, index: slot.into() };
                Ok(Place::Slot(self.slot(r, Some(Table { word, shift: VIEW_SHIFT, whole: self.whole_tables }), entry)))
            }
            Bound::Held(_) => Err("an array of the program has no place"),
            Bound::Table { .. } => Err("a view between two entries of its table"),
        }
    }
}
