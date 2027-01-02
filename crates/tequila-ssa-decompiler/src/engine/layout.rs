// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Where the game host binds what a program reads.
//!
//! | what | where |
//! |---|---|
//! | the title's root constants of slot `i` | `b<i> space2` |
//! | a root view of slot `i` | `b`, `t` or `u<i> space1` |
//! | the table of slot `i` | `b<i> space3`: the byte its first descriptor has in the heap |
//! | a view at a fixed entry of it | `b`, `t` or `u<entry>`, space `0x100 + i` |
//! | any other entry, and what a program picks | a slot of the heap |
//! | one word for each slot of the view heap, then what only rays ask | `t255 space1` |
//! | the bits of a quad mask ([`super::QuadMask`]) | `b0 space 0xE000` |
//! | the groups of a limited mesh ([`super::MeshForm`]) | `t248 space1` |
//! | a sampler the program holds itself | a slot of the sampler heap the host books |
//!
//! The numbers are the title's root slots, so nobody asks a root signature.

use super::forms::QUAD_MASK_SLOT;
use super::{Card, OwnSampler, Samplers};
use crate::clean::{Bound, Class, Element, Resource, Shape};
use crate::write::dxil::{HitPoints, Host, Place, Register, SceneWord, Slot, StartWords, Table, UnknownZero};
use std::cell::RefCell;

pub const ROOT_VIEW_SPACE: u32 = 1;
pub const ROOT_CONSTANT_SPACE: u32 = 2;
pub const TABLE_SPACE: u32 = 3;
/// Of the views of the table of slot 0; those of the others follow. The host
/// declares one table with a range without an end for each class that is read,
/// all from its first descriptor on, and binds the title's own table there.
pub const TABLE_VIEW_SPACE: u32 = 0x100;
/// The last entry of a table whose view has a register.
pub const TABLE_VIEW_LAST: u32 = 0xFFFF;
pub const QUAD_MASK_SPACE: u32 = 0xE000;
/// The word with the bits of a quad mask, four of them and nothing above. For a
/// card that needs it ([`crate::write::dxil::Faults::rows_stale`]) the host sets it
/// with every graphics root signature, for all stages.
pub const UNKNOWN_ZERO: UnknownZero = UnknownZero { word: Register { space: QUAD_MASK_SPACE, index: 0 }, shift: 4 };
/// The view words: a raw buffer, one word for each slot of the view heap.
pub const VIEW_WORDS: Register = Register { space: ROOT_VIEW_SPACE, index: 255 };
/// Slots that have a view word.
pub const VIEW_WORD_SLOTS: u32 = 1 << 21;
/// Behind the words and two for the address of each scene: the slot of the
/// points of deformed geometries, then that of strands.
pub const DEFORMED_POINTS: u32 = 3 * VIEW_WORD_SLOTS;
/// In a view word: the bytes of an element, 1 in a raw view, 0 where there is
/// no buffer.
pub const ELEMENT_MASK: u32 = (1 << START_SHIFT) - 1;
/// In a view word: the bytes in front of the console's first one.
pub const START_SHIFT: u32 = 26;
pub const START_MASK: u32 = 15;
/// In a view word: the bit of a view of texels that are whole numbers.
pub const TEXELS_SHIFT: u32 = 31;
/// The view word of a slot that holds a scene, and of no other.
pub const SCENE: u32 = 0xC000_0000;
/// Slots of the sampler heap: the title's, and behind them the programs' own.
pub const TITLE_SAMPLERS: u32 = 1024;
pub const SAMPLERS: u32 = 2048;

/// Words of a descriptor of the console, and the shift from the byte of a table
/// to a slot.
const VIEW_DWORDS: u32 = 8;
const VIEW_SHIFT: u32 = 5;
const SAMPLER_DWORDS: u32 = 4;
const SAMPLER_SHIFT: u32 = 4;

/// The answers for one program.
pub(super) struct Layout<'a> {
    pub card: Card,
    pub samplers: &'a dyn Samplers,
    /// Those the program was given, in the order it asked.
    pub own: RefCell<Vec<OwnSampler>>,
}

impl Layout<'_> {
    fn view(&self, r: &Resource, table: Option<Table>, entry: u32) -> Place {
        // The host makes a view start on 16 bytes and counts the rest in the
        // view's word, for one kind alone: a view of a table whose elements
        // may step off 16. It refuses all others that start off 16.
        let steps_off = match r.shape {
            Shape::Structured { stride } => stride == 0 || !stride.is_multiple_of(16),
            _ => false,
        };
        let buffer = matches!(r.class, Class::Read | Class::Write);
        let start = (buffer && steps_off && table.is_some() && !self.card.exact_starts())
            .then_some(StartWords { words: VIEW_WORDS, shift: START_SHIFT, mask: START_MASK });
        let element = (r.shape == Shape::Structured { stride: 0 })
            .then_some(StartWords { words: VIEW_WORDS, shift: 0, mask: ELEMENT_MASK });
        // A buffer the title made as one of `R32_UINT` texels stays one on the host,
        // where one of elements is raw: D3D12 has no atomic on the first through a
        // raw view, and the console's code for both is the same.
        let words = r.class == Class::Write && r.shape == Shape::Structured { stride: 4 };
        let texels = (words && table.is_some()).then_some(StartWords { words: VIEW_WORDS, shift: TEXELS_SHIFT, mask: 1 });
        let scene = (r.shape == Shape::Scene).then_some(SceneWord { words: VIEW_WORDS, word: SCENE });
        let held = if start.is_some() || scene.is_some() || element.is_some() || texels.is_some() { VIEW_WORD_SLOTS - 1 } else { u32::MAX };
        let last = held.min(self.card.last_view.unwrap_or(u32::MAX));
        Place::Slot(Slot { table, entry, last, start, scene, element, texels })
    }

    fn own_sampler(&self, r: &Resource, sampler: crate::clean::Sampler) -> Result<Place, &'static str> {
        let compares = r.shape == Shape::Sampler { compares: true };
        let slot = self.samplers.slot(&sampler, compares)?;
        if !(TITLE_SAMPLERS..SAMPLERS).contains(&slot) {
            return Err("a slot outside the programs' own samplers");
        }
        let asked = OwnSampler { slot, sampler, compares };
        let mut own = self.own.borrow_mut();
        if !own.contains(&asked) {
            own.push(asked);
        }
        Ok(Place::Slot(Slot { table: None, entry: slot, last: slot, start: None, scene: None, element: None, texels: None }))
    }
}

/// Whether a register says all of a view: nothing of taking turns, and of no
/// texels of 64 bits, which ask for features of their own.
fn plain(r: &Resource) -> bool {
    !r.ordered && r.element != Element::Long
}

/// A slot of the sampler heap. A number the program computes goes no further
/// than the heap does.
fn sampler(table: Option<Table>, entry: u32) -> Place {
    Place::Slot(Slot { table, entry, last: SAMPLERS - 1, start: None, scene: None, element: None, texels: None })
}

impl Host for Layout<'_> {
    fn root_constants(&self, slot: u8) -> Register {
        Register { space: ROOT_CONSTANT_SPACE, index: slot.into() }
    }

    /// D3D12 has a raw view start on 16 bytes, and so the host makes them all.
    fn views_start_on(&self) -> u32 {
        if self.card.exact_starts() { 4 } else { 16 }
    }

    fn hit_points(&self) -> Option<HitPoints> {
        Some(HitPoints { words: VIEW_WORDS, deformed: DEFORMED_POINTS, strands: DEFORMED_POINTS + 1 })
    }

    fn unknown_zero(&self) -> Option<UnknownZero> {
        Some(UNKNOWN_ZERO)
    }

    fn place(&self, r: &Resource, chosen: bool) -> Result<Place, &'static str> {
        let samples = r.class == Class::Sampler;
        // The bind refuses a table that starts outside its heap, and a table is
        // as long as the entries the title names in it. A view heap that is
        // smaller than the title's ends inside some.
        let whole = samples || self.card.last_view.is_none();
        let table = |slot: u8, shift| Some(Table { word: Register { space: TABLE_SPACE, index: slot.into() }, shift, whole });
        Ok(match r.bound {
            Bound::Fixed(s) => self.own_sampler(r, s)?,
            Bound::Root { slot: QUAD_MASK_SLOT } if r.class == Class::Constants => {
                Place::Register(Register { space: QUAD_MASK_SPACE, index: 0 })
            }
            Bound::Root { slot } => Place::Register(Register { space: ROOT_VIEW_SPACE, index: slot.into() }),
            Bound::Heap if samples => sampler(None, 0),
            Bound::Heap => self.view(r, None, 0),
            Bound::Table { slot, dword, .. } if samples && dword.is_multiple_of(SAMPLER_DWORDS) => {
                sampler(table(slot, SAMPLER_SHIFT), dword / SAMPLER_DWORDS)
            }
            Bound::Table { .. } if samples => return Err("a sampler between two entries of its table"),
            Bound::Table { slot, dword, .. } if dword.is_multiple_of(VIEW_DWORDS) => {
                let entry = dword / VIEW_DWORDS;
                let fixed = !chosen && entry <= TABLE_VIEW_LAST;
                let named = fixed && whole && self.card.view_registers();
                let register = Register { space: TABLE_VIEW_SPACE + u32::from(slot), index: entry };
                match self.view(r, table(slot, VIEW_SHIFT), entry) {
                    _ if fixed && r.class == Class::Constants => Place::Register(register),
                    // The words of the slots are there for three times as many
                    // as the heap has: no entry a register can have is past them.
                    Place::Slot(slot @ Slot { scene: None, element: None, .. }) if named && plain(r) => {
                        Place::Entry { register, slot }
                    }
                    place => place,
                }
            }
            Bound::Table { .. } => return Err("a view between two entries of its table"),
            Bound::Held(_) => return Err("an array of the program has no place"),
        })
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
