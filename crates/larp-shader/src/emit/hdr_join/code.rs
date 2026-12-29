// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! Shared GFX10 IR scanning helpers for HDR shader site matching.

use super::{Place, Fields, Inst, NULL, Operand, Program, Reg, Value};

pub(super) fn logged<T>(hash: u64, result: Result<T, &'static str>) -> Option<T> {
    result
        .map_err(|why| eprintln!("HDR-JOIN {hash:016x}: not joined: {why}"))
        .ok()
}

pub(super) struct Code<'a> {
    pub(super) p: &'a Program,
    pub(super) text: Vec<Vec<String>>,
    pub(super) defs: std::collections::HashMap<Value, Place>,
    pub(super) idoms: Vec<usize>,
}

impl<'a> Code<'a> {
    pub(super) fn new(p: &'a Program) -> Self {
        let order = crate::ir::reverse_postorder(&p.blocks);
        let mut index = vec![usize::MAX; p.blocks.len()];
        for (i, &b) in order.iter().enumerate() {
            index[b] = i;
        }
        let text = p
            .blocks
            .iter()
            .map(|b| b.insts.iter().map(|i| i.machine.text(p.wave64)).collect())
            .collect();
        let defs = p
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(b, block)| {
                block.insts.iter().enumerate().flat_map(move |(i, inst)| {
                    inst.writes.iter().map(move |&(_, value)| (value, (b, i)))
                })
            })
            .collect();
        Self {
            p,
            text,
            defs,
            idoms: crate::ir::idoms(&p.blocks, &order, &index),
        }
    }

    pub(super) fn insts(&self) -> impl Iterator<Item = (usize, usize, &'a Inst, &str)> {
        self.p
            .blocks
            .iter()
            .zip(&self.text)
            .enumerate()
            .flat_map(|(b, (block, text))| {
                block
                    .insts
                    .iter()
                    .zip(text)
                    .enumerate()
                    .map(move |(i, (inst, t))| (b, i, inst, t.as_str()))
            })
    }

    pub(super) fn dominates(&self, (from, i): Place, (mut to, j): Place) -> bool {
        if from == to {
            return i < j;
        }
        loop {
            let next = self.idoms[to];
            if next == usize::MAX || next == to {
                return false;
            }
            if next == from {
                return true;
            }
            to = next;
        }
    }
}

pub(super) fn unique<T>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

pub(super) fn scalar(op: Operand) -> Option<u8> {
    match op {
        Operand::Scalar { code, .. } => Some(code),
        _ => None,
    }
}

pub(super) fn s_load(inst: &Inst, name: &str, byte: i32) -> Option<(u8, u8)> {
    let Fields::Smem {
        base,
        data: Some(data),
        offset,
        soffset,
        ..
    } = inst.fields
    else {
        return None;
    };
    if inst.name() == name && offset == byte && scalar(soffset) == Some(NULL) {
        Some((scalar(base)?, scalar(data)?))
    } else {
        None
    }
}

/// All four descriptor dwords must come from the same table load.
pub(super) fn descriptor(code: &Code, inst: &Inst, base: u8, byte: i32) -> Option<[Value; 2]> {
    let &(b, i) = code.defs.get(&inst.read(Reg::S(base))?)?;
    let load = &code.p.blocks[b].insts[i];
    let (table, dest) =
        s_load(load, "s_load_dwordx4", byte).or_else(|| s_load(load, "s_load_dwordx8", byte))?;
    for n in 0..4 {
        if inst.read(Reg::S(base + n))? != load.write(Reg::S(dest + n))? {
            return None;
        }
    }
    Some([load.read(Reg::S(table))?, load.read(Reg::S(table + 1))?])
}

pub(super) fn find_cb_load(
    code: &Code,
    descriptor_byte: i32,
    name: &str,
    load_byte: i32,
    table: Option<[Value; 2]>,
) -> Option<(Place, Value, [Value; 2])> {
    unique(code.insts().filter_map(|(b, i, inst, _)| {
        let (base, data) = s_load(inst, name, load_byte)?;
        let actual = descriptor(code, inst, base, descriptor_byte)?;
        if table.is_some_and(|table| actual != table) {
            return None;
        }
        Some(((b, i), inst.write(Reg::S(data))?, actual))
    }))
}

pub(super) fn operands(text: &str) -> Vec<&str> {
    text.split_once(' ').map_or_else(Vec::new, |(_, o)| {
        o.split(", ")
            .map(|x| x.split(' ').next().unwrap_or(""))
            .collect()
    })
}

pub(super) fn vreg(x: &str) -> Option<u8> {
    x.strip_prefix('v').and_then(|n| n.parse().ok())
}

/// The value `inst` reads from VGPR `r`.
pub(super) fn read(inst: &Inst, r: u8) -> Option<Value> {
    inst.read(Reg::V(r))
}

/// The join's site in `p`, read from its code, or why it is not found.
///
/// The shape, as in 7c649c422f6208e4: three `v_add_f32 d, lit(0x3b4b7e21), s` (the ungraded
/// picture plus a constant: red, blue, green in that order); three
/// `v_mul_legacy_f32 d, lit(0x41600000), s` (times 14); then in the same block the 3-D

pub(super) fn sample_2d_rgb(code: &Code, table: [Value; 2], descriptor_byte: i32) -> Option<(Place, [Value; 3])> {
    unique(code.insts().filter_map(|(b, i, inst, t)| {
        let Fields::Image {
            rsrc,
            dim: 1,
            dmask: 7,
            ..
        } = inst.fields
        else {
            return None;
        };
        if b != 0
            || inst.name() != "image_sample_lz"
            || descriptor(code, inst, scalar(rsrc)?, descriptor_byte) != Some(table)
        {
            return None;
        }
        let dst = *operands(t).first()?;
        let base = dst
            .strip_prefix("v[")
            .and_then(|s| s.split(':').next())
            .and_then(|n| n.parse::<u8>().ok())?;
        let rgb = [
            inst.write(Reg::V(base))?,
            inst.write(Reg::V(base + 1))?,
            inst.write(Reg::V(base + 2))?,
        ];
        Some(((b, i), rgb))
    }))
}

pub(super) fn find_cb_load_reg(
    code: &Code,
    descriptor_byte: i32,
    name: &str,
    load_byte: i32,
    table: Option<[Value; 2]>,
) -> Option<(Place, u8, [Value; 2])> {
    unique(code.insts().filter_map(|(b, i, inst, _)| {
        let (base, data) = s_load(inst, name, load_byte)?;
        let actual = descriptor(code, inst, base, descriptor_byte)?;
        if table.is_some_and(|t| actual != t) {
            return None;
        }
        Some(((b, i), data, actual))
    }))
}
