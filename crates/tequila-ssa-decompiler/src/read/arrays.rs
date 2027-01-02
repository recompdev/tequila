//! Pass 2d: arrays a program keeps in registers and takes an element of by a
//! number. The line names the first register and M0 says how far from it, so
//! it may touch any register the number can lead to: the less is known of the
//! number, the more of them. Past the last register a program uses there is
//! nothing to read.

use super::Refused;
use super::blocks::{Block, Inst};
use super::gfx10::{Fields, Operand};
use super::registers::{M0, Reg};
use super::values::Graph;

#[path = "arrays_reach.rs"]
mod reach;
#[cfg(test)]
#[path = "arrays_tests.rs"]
mod tests;

/// The first register of the array a line reads or writes, and whether it
/// writes.
pub fn array(inst: &Inst) -> Option<(u16, bool)> {
    let Fields::Valu(v) = &inst.fields else { return None };
    let (op, writes) = match inst.name() {
        "v_movrels_b32" => (v.src.first()?, false),
        "v_movreld_b32" => (v.dst.as_ref()?, true),
        _ => return None,
    };
    if let Operand::Vector { reg, .. } = *op { Some((reg, writes)) } else { None }
}

/// Gives each such line the registers it may touch.
pub fn extents(blocks: &mut [Block], numbered: impl Fn(&[Block]) -> Result<Graph, Refused>) -> Result<(), Refused> {
    let all = || blocks.iter().flat_map(|b| &b.insts);
    if !all().any(|i| array(i).is_some()) {
        return Ok(());
    }
    let used = all().flat_map(|i| i.touched.reads.iter().chain(&i.touched.writes)).filter(|r| r.is_vector());
    let bases = all().filter_map(|i| array(i).map(|a| Reg::vector(a.0)));
    let last = i64::from(used.copied().chain(bases).max().map_or(0, |r| r.0 - Reg::vector(0).0));
    let g = numbered(blocks)?;
    let mut reach = reach::Reach::new(blocks, &g);
    let mut found = Vec::new();
    for &b in &g.order {
        for (k, inst) in blocks[b].insts.iter().enumerate() {
            let Some((base, writes)) = array(inst) else { continue };
            let (low, high) = g.lines[b][k].read(Reg::scalar(M0)).map_or(reach::ANY, |n| reach.of(n));
            let at = |x: i64| (i64::from(base) + x).clamp(0, last) as u16;
            found.push((b, k, at(low)..=at(high), writes));
        }
    }
    for (b, k, all, writes) in found {
        let touched = &mut blocks[b].insts[k].touched;
        let all: Vec<Reg> = all.map(Reg::vector).collect();
        let more = all.iter().filter(|r| !touched.reads.contains(r)).copied().collect::<Vec<_>>();
        touched.reads.extend(more);
        if writes {
            touched.writes = all;
        }
    }
    Ok(())
}
