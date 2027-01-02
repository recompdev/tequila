//! Pass 2a: where the scalar registers run out, the compiler keeps some of them
//! in single lanes of a vector register nothing else uses. Such a lane is one
//! more scalar register here, and the lines that fill and read it are copies:
//! no value of the program.

use crate::hash::{Map as HashMap, Set as HashSet};

use super::Refused;
use super::blocks::{Block, Inst};
use super::gfx10::{Fields, Operand};
use super::registers::{self, Reg};

/// The vector register and lane a line moves a scalar register to or from, and
/// that scalar register.
fn moved(inst: &Inst) -> Option<((u16, u32), Operand, bool)> {
    let Fields::Valu(v) = &inst.fields else { return None };
    let lane = |op: Option<&Operand>| match op {
        Some(&Operand::Const(c @ 128..=191)) => Some(u32::from(c) - 128),
        _ => None,
    };
    match (inst.name(), &v.dst, &v.src[..]) {
        ("v_writelane_b32", Some(Operand::Vector { reg, .. }), [from @ Operand::Scalar { .. }, at, ..]) => {
            Some(((*reg, lane(Some(at))?), *from, true))
        }
        ("v_readlane_b32", Some(to @ Operand::Scalar { .. }), [Operand::Vector { reg, .. }, at, ..]) => {
            Some(((*reg, lane(Some(at))?), *to, false))
        }
        _ => None,
    }
}

pub fn unspill(blocks: &mut [Block]) -> Result<(), Refused> {
    let all = || blocks.iter().flat_map(|b| &b.insts);
    let mut kept: HashSet<u16> = all().filter_map(moved).filter(|m| m.2).map(|m| m.0.0).collect();
    if kept.is_empty() {
        return Ok(());
    }
    for inst in all().filter(|i| moved(i).is_none()) {
        for r in inst.touched.reads.iter().chain(&inst.touched.writes).filter(|r| r.is_vector()) {
            kept.remove(&(r.0 - Reg::vector(0).0));
        }
    }
    let mut slots: HashMap<(u16, u32), u16> = HashMap::default();
    for inst in blocks.iter_mut().flat_map(|b| &mut b.insts) {
        let Some((at, register, fills)) = moved(inst).filter(|m| kept.contains(&m.0.0)) else { continue };
        let next = slots.len() as u16;
        let slot = *slots.entry(at).or_insert(next);
        if slot >= Reg::MOST_SPILLED {
            return Err(Refused::not_yet(inst.offset(), "too many scalar registers kept in lanes"));
        }
        let (slot, own) = (vec![Reg::spilled(slot)], registers::of(&register, 1));
        let (from, to) = if fills { (own, slot) } else { (slot, own) };
        (inst.touched.reads, inst.touched.writes) = (from, to);
        inst.fields = Fields::Copy;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::blocks::blocks;
    use super::*;

    /// `v_writelane_b32 v5, s3, 2`, `v_readlane_b32 s7, v5, 2`, and a line.
    fn program(between: u32) -> Vec<Block> {
        let words = [0xD761_0005, 0x0001_0403, between, 0xD760_0007, 0x0001_0505, 0xBF81_0000];
        let code: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        blocks(&code, false).unwrap()
    }

    #[test]
    fn a_lane_that_only_keeps_a_register_is_one_more_register() {
        // v_mov_b32 v1, v2
        let mut b = program(0x7E02_0302);
        assert_eq!(b[0].insts[0].name(), "v_writelane_b32");
        assert_eq!(b[0].insts[2].name(), "v_readlane_b32");
        unspill(&mut b).unwrap();
        let (fill, read) = (&b[0].insts[0].touched, &b[0].insts[2].touched);
        assert_eq!(fill.reads, [Reg::scalar(3)]);
        assert_eq!(fill.writes, read.reads);
        assert_eq!(read.writes, [Reg::scalar(7)]);
        assert!(!b[0].insts[0].is_vector());
    }

    #[test]
    fn a_register_with_another_use_is_left() {
        // v_mov_b32 v1, v5
        let mut b = program(0x7E02_0305);
        unspill(&mut b).unwrap();
        assert!(b[0].insts[0].is_vector());
    }
}
