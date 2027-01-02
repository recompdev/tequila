//! The clean program as DXIL.
//!
//! - `host`: what the host answers, where a resource is bound and what its
//!   card needs.
//! - `lower`: small passes on a copy of the clean program, until every line is
//!   one DXIL can say and the options are met.
//! - `emit`: the lines as a module, one rule each. No question about a card
//!   is asked here.
//! - `format`: the module as bytes. Knows nothing of shaders.

mod emit;
mod format;
mod host;
mod lower;
#[cfg(test)]
mod stage_tests;
#[cfg(test)]
pub(crate) mod tests;

use crate::clean::{Clean, check};
use crate::pass;
pub use emit::entry::{BindingClass, RootBinding};
pub(super) use emit::{Texel, comes_wide};
pub(super) use host::Says;
pub use lower::{By, Turns};
pub use host::{Faults, HitPoints, Host, Options, Place, Register, SceneWord, Slot, StartWords, Table, UnknownZero, Waves};

/// A program of the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shader {
    /// The container D3D12 takes.
    pub dxil: Vec<u8>,
    /// What the root signature has to bind: only what some line reads. Views
    /// taken from a heap are not here.
    pub bindings: Vec<RootBinding>,
}

/// Why a clean program is not written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// No rule for it yet, or none that is right.
    #[error("{what}{}", at(*.place))]
    NoRule { what: String, place: u32 },
    #[error(transparent)]
    Broken(#[from] pass::Broken),
    /// An error of `emit`.
    #[error("the module is no valid program: {what} (block {block}, instruction {inst:?})")]
    Module { what: &'static str, block: u32, inst: Option<u32> },
}

fn at(place: u32) -> String {
    if place == u32::MAX { String::new() } else { format!(", at {place:#x}") }
}

pub(super) fn no_rule<T>(what: impl Into<String>, place: u32) -> Result<T, Refused> {
    Err(Refused::NoRule { what: what.into(), place })
}

/// How each loop of a clean program ends, an outer one before those in it, and
/// the turns it is held to.
pub fn loops(p: &Clean) -> Vec<Turns> {
    lower::loops(p)
}

/// A program after every pass, and what is known of it: all that a writer of a
/// PC program starts from. DXIL and the PC text both take it apart field by
/// field, so a fact that only one of them has heard of does not compile.
pub(super) struct Lowered {
    pub says: Says,
    /// The place of each resource some line names.
    pub places: Vec<Option<Place>>,
    /// The joins that hold 0 before anything is stored in them.
    pub from_zero: Vec<bool>,
    /// What the texels of each resource are.
    pub texels: Vec<Texel>,
}

/// The passes, on `p`, for the host and its card. The only way from a clean
/// program to one that a PC runs.
pub(super) fn lowered(p: &mut Clean, host: &dyn Host, options: &Options) -> Result<Lowered, Refused> {
    let own = lower::points::run(p, host)?;
    // Asked before a pass changes the shape the host knows the view by.
    let mut places = host::places(p, host, own)?;
    let says = lower::lower(p, options)?;
    host::places_of_more(p, host, &mut places)?;
    // In every build: DXIL whose values are not made where they are read is
    // for a driver to stumble over.
    check::check(p).map_err(|broken| pass::Broken::Rule { pass: "lowering", broken })?;
    Ok(Lowered { says, places, from_zero: emit::from_zero(p), texels: emit::texels(p) })
}

/// Writes one program after another and keeps its memory between them. What it
/// wrote before does not change what it writes.
#[derive(Default)]
pub struct Writer {
    module: format::Module,
    /// The copy the passes work on.
    program: Option<Clean>,
}

impl Writer {
    pub fn write(&mut self, program: &Clean, host: &dyn Host, options: &Options) -> Result<Shader, Refused> {
        let entry = self.build(program, host, options)?;
        self.module.shorten();
        let fault = |f: format::Fault| Refused::Module { what: f.what, block: f.block, inst: f.inst };
        let bitcode = self.module.serialise(entry.counts_helpers()).map_err(fault)?;
        Ok(entry.finish(&bitcode))
    }

    /// The most turns each loop of the program last written takes, or the place
    /// of the first that nothing ends.
    #[cfg(test)]
    pub(crate) fn turns(&self) -> Result<Vec<u32>, u32> {
        lower::ended(self.program.as_ref().expect("a program was written"))
    }

    /// The finished module, still to be written as bytes.
    fn build(&mut self, program: &Clean, host: &dyn Host, options: &Options) -> Result<emit::entry::Entry, Refused> {
        let copy = match &mut self.program {
            Some(copy) => {
                copy.clone_from(program);
                copy
            }
            none => none.insert(program.clone()),
        };
        let lowered = lowered(copy, host, options)?;
        self.module.clear();
        emit::program(copy, &lowered, host, &mut self.module)
    }
}
