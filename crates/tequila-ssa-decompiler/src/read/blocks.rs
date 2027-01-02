//! Pass 2: the instructions in blocks, without those that do nothing.

use super::Refused;
use super::{barriers, ordered};
use super::gfx10::{self, Fields, Flow, Instruction, Operand};
use super::registers::{self, EXEC, Reg, Touched, VCC};

#[derive(Debug, Clone)]
pub struct Inst {
    pub machine: Instruction,
    pub fields: Fields,
    pub touched: Touched,
    /// It runs in the order of the triangles.
    pub ordered: bool,
}

impl Inst {
    pub fn name(&self) -> &'static str {
        self.machine.name().unwrap_or("")
    }

    pub fn offset(&self) -> usize {
        self.machine.offset
    }

    /// Whether it does something beside making a number.
    pub fn has_effect(&self) -> bool {
        let name = self.name();
        name.contains("_store")
            || name.contains("_atomic")
            || matches!(name, "s_barrier" | "s_waitcnt_vscnt" | "exp" | "s_sendmsg")
            || name.starts_with("ds_") && !name.starts_with("ds_read") && !matches!(name, "ds_swizzle_b32" | "ds_bpermute_b32")
            || matches!(self.fields, Fields::Kill { .. })
    }

    pub fn is_vector(&self) -> bool {
        !matches!(self.fields, Fields::Sop { .. } | Fields::Sopp { .. } | Fields::Smem { .. } | Fields::Copy)
    }

    /// It moves a register somewhere else, whatever it holds.
    pub fn is_copy(&self) -> bool {
        matches!(self.fields, Fields::Copy)
    }

    /// It moves scalar registers to others, none of which has a use of its own.
    pub fn is_scalar_copy(&self) -> bool {
        let plain = |r: &Reg| r.is_scalar() && r.0 < u16::from(VCC);
        let Fields::Sop { src, .. } = &self.fields else { return false };
        matches!(self.name(), "s_mov_b32" | "s_mov_b64")
            && matches!(src[0], Operand::Scalar { .. })
            && self.touched.reads.iter().chain(&self.touched.writes).all(plain)
    }

    /// The registers it computes with: not the mask a vector one runs under.
    pub fn operands(&self) -> impl Iterator<Item = Reg> + '_ {
        let mask = |r: &Reg| r.0 == u16::from(EXEC) || r.0 == u16::from(EXEC) + 1;
        self.touched.reads.iter().copied().filter(move |r| !self.is_vector() || !mask(r))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Jump(usize),
    /// The block's last instruction decides.
    Branch { taken: usize, next: usize },
    End,
}

impl Exit {
    pub fn targets(self) -> Vec<usize> {
        match self {
            Exit::Jump(t) => vec![t],
            Exit::Branch { taken, next } => vec![taken, next],
            Exit::End => vec![],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Block {
    pub offset: usize,
    pub insts: Vec<Inst>,
    pub exit: Exit,
}

/// Of a program whose group may be larger than a wave.
#[cfg(test)]
pub fn blocks(code: &[u8], wave64: bool) -> Result<Vec<Block>, Refused> {
    blocks_of(code, wave64, false)
}

/// `one_wave`: a wave holds the whole group.
pub fn blocks_of(code: &[u8], wave64: bool, one_wave: bool) -> Result<Vec<Block>, Refused> {
    let (blocks, unknown) = parted(code, wave64, one_wave)?;
    unknown.into_iter().next().map_or(Ok(blocks), Err)
}

/// Every instruction nobody can read yet, for a list of reasons: `blocks_of`
/// stops at the first.
pub fn unknown(code: &[u8], wave64: bool) -> Vec<Refused> {
    parted(code, wave64, false).map_or(vec![], |p| p.1)
}

/// The blocks without the lines that are not known, and those.
fn parted(code: &[u8], wave64: bool, one_wave: bool) -> Result<(Vec<Block>, Vec<Refused>), Refused> {
    let mut unknown = vec![];
    let mut list = gfx10::decode(code)?;
    let mut flows = list
        .iter()
        .map(|i| gfx10::control(i, code, |at| list[..list.partition_point(|x| x.offset < at)].last()))
        .collect::<Result<Vec<_>, _>>()?;
    let inside = ordered::unwait(&mut list, &mut flows)?;
    barriers::drop_own_waits(&mut list);
    barriers::show(&mut list, &flows, wave64, one_wave);
    let mut starts = vec![0];
    for (i, flow) in flows.iter().enumerate() {
        if let Flow::Jump(t) | Flow::Branch(t) = *flow {
            starts.push(t);
        }
        if *flow != Flow::Next {
            starts.extend(list.get(i + 1).map(|n| n.offset));
        }
    }
    starts.sort_unstable();
    starts.dedup();
    let block_at = |offset: usize| starts.binary_search(&offset).map_err(|_| Refused::Code { offset, reason: "a jump into a block" });
    let mut out: Vec<Block> = starts.iter().map(|&offset| Block { offset, insts: vec![], exit: Exit::End }).collect();
    let nexts: Vec<Option<usize>> = (0..list.len()).map(|i| list.get(i + 1).map(|n| n.offset)).collect();
    for ((machine, flow), next) in list.into_iter().zip(flows).zip(nexts) {
        let b = starts.partition_point(|&s| s <= machine.offset) - 1;
        let offset = machine.offset;
        let after = || next.ok_or(Refused::Code { offset, reason: "falls off the code" }).and_then(block_at);
        if flow != Flow::Next || next.is_none_or(|n| starts.binary_search(&n).is_ok()) {
            out[b].exit = match flow {
                Flow::Next => Exit::Jump(after()?),
                Flow::Jump(t) => Exit::Jump(block_at(t)?),
                Flow::Branch(t) if Some(t) == next => Exit::Jump(after()?),
                Flow::Branch(t) => Exit::Branch { taken: block_at(t)?, next: after()? },
                Flow::Stop if machine.name() == Some("s_setpc_b64") => {
                    unknown.push(Refused::not_yet(offset, "a jump to an address in registers"));
                    Exit::End
                }
                Flow::Stop => Exit::End,
            };
        }
        if flow != Flow::Next && !matches!(out[b].exit, Exit::Branch { .. }) {
            if machine.name() == Some("s_setpc_b64") {
                drop_address(&mut out[b].insts);
            }
            continue;
        }
        let fields = machine.fields(wave64);
        match registers::touched(&machine, &fields, 1 + u8::from(wave64)) {
            Ok(Some(touched)) => out[b].insts.push(Inst { machine, fields, touched, ordered: inside.contains(&offset) }),
            Ok(None) => {}
            Err(name) => unknown.push(Refused::not_yet(offset, name)),
        }
    }
    past_empty(&mut out);
    Ok((out, unknown))
}

/// The lines that make the address of a jump farther than a branch reaches,
/// `s_getpc_b64`, `s_add_u32` and `s_addc_u32`, are part of the jump.
fn drop_address(insts: &mut Vec<Inst>) {
    let steps = [["s_getpc_b64"; 2], ["s_add_u32", "s_sub_u32"], ["s_addc_u32", "s_subb_u32"]];
    let Some(first) = insts.len().checked_sub(steps.len()) else { return };
    if insts[first..].iter().zip(steps).all(|(i, names)| names.contains(&i.name())) {
        insts.truncate(first);
    }
}

/// A way to a block that does nothing leads to where that one goes: the filler
/// behind a loop is not a second place to leave it for.
fn past_empty(blocks: &mut [Block]) {
    let on: Vec<usize> = (0..blocks.len())
        .map(|mut t| {
            for _ in 0..blocks.len() {
                match blocks[t].exit {
                    Exit::Jump(n) if blocks[t].insts.is_empty() => t = n,
                    _ => break,
                }
            }
            t
        })
        .collect();
    for b in blocks {
        b.exit = match b.exit {
            Exit::Jump(t) => Exit::Jump(on[t]),
            Exit::Branch { taken, next } if on[taken] == on[next] => {
                b.insts.pop();
                Exit::Jump(on[next])
            }
            Exit::Branch { taken, next } => Exit::Branch { taken: on[taken], next: on[next] },
            Exit::End => Exit::End,
        };
    }
}
