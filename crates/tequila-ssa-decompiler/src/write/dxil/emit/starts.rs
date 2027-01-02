//! What a join holds before anything is stored in it.
//!
//! Undefined, which costs nothing, except where the value can say which
//! descriptor or which address a line reads. The card's compiler may read a
//! descriptor before the test that guards the line, and an undefined index is
//! then any descriptor: a page fault. Such a join starts at zero.

use crate::clean::{Address, Clean, Op, Scalar, Stmt, Value, each_line};
use crate::uses::sets;

/// For each join, whether a place in memory is made from it.
pub(in crate::write::dxil) fn places(p: &Clean) -> Vec<bool> {
    let mut work: Vec<Value> = Vec::new();
    each_line(p, p.main, &mut |s| {
        let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
        let Op::Access(a) = p.def(v).op else { return };
        let a = p.access(a);
        work.extend(a.bindings().filter_map(|b| b.index));
        match a.at {
            Address::Bytes(o) => work.extend(o.value),
            Address::Element { index, byte } => work.extend([Some(index), byte.value].into_iter().flatten()),
            Address::Texel(_) | Address::Whole => {}
        }
    });
    let sets = sets(p);
    let mut found = vec![false; p.joins.len()];
    let mut seen = vec![false; p.values.len()];
    while let Some(v) = work.pop() {
        if std::mem::replace(&mut seen[v.0 as usize], true) || p.ty(v).scalar == Scalar::Bool {
            continue;
        }
        match p.def(v).op {
            Op::Join(j) => {
                found[j.0 as usize] = true;
                work.extend(&sets[j.0 as usize]);
            }
            // What memory holds is defined; its own place is on the list.
            Op::Access(_) => {}
            _ => p.each_arg(v, |a| work.push(a)),
        }
    }
    found
}
