//! DXIL as a format: an LLVM 3.7 module, its bitcode and the container round
//! it. Nothing here knows of shaders, hosts or cards.

mod bitstream;
mod container;
mod jumps;
#[cfg(test)]
mod listing;
#[expect(dead_code, reason = "group memory, atomics, 16-bit values and pixels need the rest of the format")]
mod module;
mod pipeline;
mod serialise;
mod signature;
mod verify;

pub(super) use container::build as container;
pub(super) use module::{Attr, Bin, Block, Cast, Md, Module, Pred, Rmw, Term, Ty, V};
pub(super) use pipeline::{Kind, Pipeline};
pub(super) use signature::{Element, components, part as signature_part, reaches};
pub(super) use verify::Fault;

fn words(out: &mut Vec<u8>, words: &[u32]) {
    out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
}
