//! What the console has as one operation and a PC language has not, in words
//! both writers can say: the plain form an author would write.
//!
//! Whole numbers come out the same for every operand. Floats are written as an
//! author writes them, and each table says where that differs from the console:
//! a guard stands only where the difference would be seen.
//! One expression has
//! one form, whatever program it is in: two passes that compute one position
//! must agree.
//!
//! A row's result may need another row, so the tables run until none fits.

mod between;
mod bounds;
mod classes;
mod cubes;
mod division;
mod edges;
mod floats;
mod folds;
mod gathers;
mod group_halves;
mod group_memory;
mod held;
mod lanes;
mod least_texel;
mod levels;
mod norms;
mod poles;
mod products;
mod quads;
mod read_back;
mod stored;
mod sums;
mod words;

use crate::clean::{Clean, Def, Sampler};
use crate::rules::{Rule, lowers, rewrite};

/// Which form a card's driver knows best.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Forms {
    /// Whole division goes through the reciprocal: the driver's own is longer.
    pub divide_by_reciprocal: bool,
}

const TABLES: [&[Rule]; 5] = [words::TABLE, folds::TABLE, floats::TABLE, cubes::TABLE, classes::TABLE];

/// The values that go between two stages. Once and before anything else: what
/// is asked of an output is asked of the value that goes there.
pub(super) fn between(p: &mut Clean) -> bool {
    between::run(p)
}

/// `precise` sums, in front of the other products, where the host has a fused
/// sum by name.
pub(super) fn sums(p: &mut Clean) -> bool {
    sums::run(p)
}

/// The sums of a position, where the host has no fused sum by name.
pub(super) fn twice(p: &mut Clean) -> bool {
    sums::twice(p)
}

/// Products and sums, once and before anything else: where a value goes is asked
/// of the program as it was read.
pub(super) fn products(p: &mut Clean) -> bool {
    norms::run(p) | edges::run(p) | poles::run(p) | products::run(p)
}

/// Whole divisions, where the driver does them badly; `fused`: the host has a
/// fused sum by name. Once: what is left is by a constant.
pub(super) fn division(p: &mut Clean, forms: &Forms, fused: bool) -> bool {
    forms.divide_by_reciprocal && division::run(p, fused)
}

/// Holds each access to group memory inside it, where the card does not
/// (`Options::group_block`), and gives halves their words. Once: a held one would
/// be held again.
pub(crate) fn group_memory(p: &mut Clean, block: Option<u32>) -> bool {
    group_memory::run(p, block) | group_halves::run(p)
}

/// Reads the lanes that a pattern names, by number. Once: which lanes run is
/// asked of the program as it was read.
pub(super) fn lanes(p: &mut Clean) -> bool {
    lanes::run(p)
}

/// The face of a cube and the place on it, in plain lines.
pub(crate) fn cubes(p: &mut Clean) {
    while rewrite(p, &[cubes::TABLE]) {}
}

/// The samplers that [`gathers`] may ask a host for, beside those `p` holds.
pub fn least_samplers(p: &Clean) -> Vec<Sampler> {
    gathers::least_samplers(p)
}

/// Loads the texels of a gather at a level the program names, or reads the
/// least of them where no more is asked.
pub(super) fn gathers(p: &mut Clean) -> bool {
    gathers::run(p)
}

/// Moves what pixels ask of a neighbour in front of the branch it may not take.
pub(super) fn early(p: &mut Clean) -> bool {
    held::run(p)
}

/// Gives slopes to the samples that have no quad to take their level from. Once
/// and in front of [`quads`], whose lines it makes.
pub(super) fn levels(p: &mut Clean) -> bool {
    levels::run(p)
}

/// Differences over the quad of a compute program. Once, behind [`lanes`]: it
/// asks for the lanes that run by itself.
pub(super) fn quads(p: &mut Clean) -> bool {
    quads::run(p)
}

/// Lets a group see what its other lanes stored before it met.
pub(super) fn read_back(p: &mut Clean) -> bool {
    read_back::run(p)
}

/// Puts the PC form in place of each operation that needs one.
pub(super) fn run(p: &mut Clean) -> bool {
    let by_table = rewrite(p, &TABLES);
    classes::run(p) || by_table
}

pub(super) fn gone(p: &Clean, d: &Def) -> bool {
    lowers(&TABLES, p, d) || classes::gone(p, d) || products::gone(d) || lanes::gone(p, d)
}
