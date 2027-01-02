// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What DXIL cannot say, or a card does badly, in words it can. Each pass does
//! one thing to the clean program and says whether it changed something.

mod above;
mod addresses;
mod answers;
mod arithmetic;
mod arrays;
mod branches;
mod decided;
mod marks;
mod mesh;
mod neighbours;
mod no_hit;
mod nvidia;
mod one_lane;
mod opposites;
mod pairs;
pub(super) mod points;
mod quad_place;
mod rays;
mod repeats;
mod shared_rays;
mod tables;
mod threads;
mod turns;
mod wave;

#[cfg(test)]
pub(super) use turns::ended;
pub(super) use turns::loops;
pub use turns::{By, Turns};

use super::{Options, Refused, Says, no_rule};
use crate::clean::{Clean, Stage};
use crate::dead;
use crate::pass::{Pass, checked, once, settle};
use crate::savings::Saving;
use crate::write::pc_forms;

const FIRST: [Pass<Options>; 20] = [
    Pass::new("between stages", |p, _| pc_forms::between(p)),
    Pass::new("place in the quad", quad_place::run),
    Pass::new("arrays", arrays::run),
    Pass::new("mesh", mesh::run),
    Pass::new("tables", tables::run),
    Pass::new("answers", answers::run),
    Pass::new("gathers", |p, _| pc_forms::gathers(p)),
    // While a sum is one line, and in front of the reciprocals of ours.
    Pass::new("reciprocals", nvidia::reciprocals::run),
    Pass::new("points", nvidia::points::run),
    Pass::new("sums", |p, o| by_name(p, o) && pc_forms::sums(p)),
    // Of the card, not of the stage: a depth that a pixel program writes is a
    // position too, and stays a `mad` where the driver has the name.
    Pass::new("twice", |p, o| !o.fused_by_name && pc_forms::twice(p)),
    Pass::new("products", |p, _| pc_forms::products(p)),
    Pass::new("division", |p, o| pc_forms::division(p, &o.forms, by_name(p, o))),
    Pass::new("early", |p, _| pc_forms::early(p)),
    Pass::new("levels", |p, _| pc_forms::levels(p)),
    Pass::new("lanes", |p, _| pc_forms::lanes(p)),
    Pass::new("quads", |p, _| pc_forms::quads(p)),
    Pass::new("threads", |p, o| threads::run(p, o)),
    Pass::new("rays", rays::run),
    Pass::new("adds", nvidia::adds::run),
];

/// Behind the limits of the loops.
const SECOND: [Pass<Options>; 4] = [
    Pass::new("group memory", |p, o| pc_forms::group_memory(p, o.group_block)),
    Pass::new("read back", |p, _| pc_forms::read_back(p)),
    Pass::new("neighbours", neighbours::run).saves(Saving::Neighbours),
    Pass::new("one lane", one_lane::run).saves(Saving::OneLane),
];

const PASSES: [Pass<Options>; 6] = [
    Pass::new("PC forms", |p, _| pc_forms::run(p)).gone(|p, d, _| pc_forms::gone(p, d)),
    Pass::new("arithmetic", arithmetic::run).gone(arithmetic::gone),
    Pass::new("opposites", opposites::run).saves(Saving::Opposites),
    Pass::new("branches", branches::run),
    Pass::new("addresses", addresses::run).gone(addresses::gone),
    // What the others put something else in place of.
    Pass::new("dead", |p, _| dead::dead(p)),
];

/// Asked of the lines as they will be written: what these make must not be put
/// together again.
const CARD: [Pass<Options>; 2] = [Pass::new("helpers", nvidia::helpers::run), Pass::new("numbers", nvidia::numbers::run)];

/// What is there twice once all of it is written out.
const LAST: [Pass<Options>; 7] = [
    // While each ray has a query of its own.
    Pass::new("no hit", no_hit::run),
    Pass::new("decided", |p, _| decided::run(p)).saves(Saving::Decided),
    Pass::new("above", |p, _| above::run(p)).saves(Saving::Above),
    Pass::new("repeats", |p, _| repeats::run(p)).saves(Saving::Repeats),
    Pass::new("marks", marks::run).saves(Saving::Marks),
    Pass::new("dead", |p, _| dead::dead(p)),
    // Of the lines that are left: one that is gone keeps no query in use.
    Pass::new("shared rays", |p, _| shared_rays::run(p)).saves(Saving::SharedRays),
];

/// Whether a fused sum is asked for by name: in front of the rasteriser the AMD
/// driver takes a `mad` apart.
fn by_name(p: &Clean, options: &Options) -> bool {
    options.fused_by_name && matches!(p.stage, Stage::Vertex | Stage::Mesh { .. } | Stage::Geometry { .. })
}

/// Makes of `p` a program `emit` has a rule for each line of, and answers what
/// the module says beside its lines.
pub(super) fn lower(p: &mut Clean, options: &Options) -> Result<Says, Refused> {
    checked(p, "the passes before writing")?;
    let pairs::Done { limits, plan } = match pairs::run(p, options) {
        Ok(done) => done,
        Err(why) => return no_rule(why, u32::MAX),
    };
    checked(p, "pairs of lanes")?;
    if let Err(why) = nvidia::meets::run(p, options, plan) {
        return no_rule(why, u32::MAX);
    }
    checked(p, "meetings of the group")?;
    // Asked of the program itself, before ours are among its accesses.
    let wave = match wave::size(p, options) {
        Ok(wave) => wave,
        Err(why) => return no_rule(why, u32::MAX),
    };
    let count_helpers = p.helpers_count && p.looks_across();
    let fused_by_name = by_name(p, options);
    once(p, options, &FIRST)?;
    if turns::run(p, &limits) {
        checked(p, "turns")?;
    }
    once(p, options, &SECOND)?;
    settle(p, options, &PASSES)?;
    once(p, options, &CARD)?;
    once(p, options, &LAST)?;
    if let Err(place) = turns::ended(p) {
        return no_rule("a loop with neither an end nor a limit", place);
    }
    let rows_unnamed = options.faults.rows_stale && !matches!(p.stage, Stage::Compute { .. });
    let aligned = options.savings.has(Saving::Aligned);
    Ok(Says { wave, count_helpers, fused_by_name, rows_unnamed, aligned })
}
