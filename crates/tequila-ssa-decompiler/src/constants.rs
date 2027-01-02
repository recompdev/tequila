//! What the caller gives in a constant buffer: its fields have no names in a
//! container, their places are what names them.

use crate::clean::{Address, Class, Clean, Op, ResourceId, Value, What};

/// The word of a constant buffer that `v` is.
pub fn word(p: &Clean, v: Value) -> Option<(ResourceId, u32)> {
    let d = p.def(v);
    match d.op {
        Op::Bits => word(p, d.args[0]),
        Op::Part(n) => word(p, d.args[0]).map(|(on, first)| (on, first + u32::from(n))),
        Op::Access(a) => {
            let a = p.access(a);
            let (Some(on), Address::Bytes(at), What::Load { .. }) = (a.on, a.at, a.what) else { return None };
            let constants = p.resources[on.resource.0 as usize].class == Class::Constants;
            (constants && on.index.is_none() && at.value.is_none()).then_some((on.resource, at.fixed / 4))
        }
        _ => None,
    }
}
