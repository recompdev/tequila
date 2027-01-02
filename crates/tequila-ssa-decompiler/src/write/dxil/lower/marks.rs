//! The number of a descriptor with a mask of the bits that its way to bytes
//! loses. The AMD driver's own shift loses them too, but of a number that is
//! the same for all lanes it keeps the mask in front of it. Where the number
//! may differ it does not, and it sees by itself that this one does not: no
//! loop comes of it.

use crate::clean::{Binding, Clean, Op, Value};
use crate::write::dxil::Options;
use crate::write::dxil::emit::has_texels;

/// The shift from a number to the bytes of a view.
const VIEW: u32 = 5;

pub(super) fn run(p: &mut Clean, options: &Options) -> bool {
    if !options.masks_same_number {
        return false;
    }
    let mut changed = false;
    for i in 0..p.accesses.len() {
        let Some(on) = p.accesses[i].on.filter(|on| {
            has_texels(p.resources[on.resource.0 as usize].shape) && !on.per_lane && on.index.is_some_and(|n| masked(p, n))
        }) else { continue };
        p.accesses[i].on = Some(Binding { per_lane: true, ..on });
        changed = true;
    }
    changed
}

/// Whether `v` has only the bits that are kept of a number of views, or of one
/// of pairs of them and more.
fn masked(p: &Clean, v: Value) -> bool {
    let (v, up) = match p.def(v) {
        d if d.op == Op::ShiftLeft => (d.args[0], p.constant(d.args[1]).unwrap_or(0)),
        _ => (v, 0),
    };
    let d = p.def(v);
    d.op == Op::And && VIEW + up < 32 && p.constant(d.args[1]) == Some(u32::MAX >> (VIEW + up))
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
