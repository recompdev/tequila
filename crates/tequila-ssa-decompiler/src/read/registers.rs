//! Which registers each instruction reads and writes.

use super::gfx10::{Encoding, Fields, Instruction, NULL, Operand};

/// One 32-bit register, the scalar condition bit, or a lane flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reg(pub u16);

pub const VCC: u8 = 106;
pub const M0: u8 = 124;
pub const EXEC: u8 = 126;

impl Reg {
    pub const SCC: Reg = Reg(128);
    const VECTOR: u16 = 256;
    const SPILLED: u16 = 512;
    /// How many scalar registers may be kept in lanes.
    pub const MOST_SPILLED: u16 = Self::FLAG - Self::SPILLED;
    const FLAG: u16 = 768;

    pub const fn scalar(code: u8) -> Reg {
        Reg(code as u16)
    }

    pub const fn vector(n: u16) -> Reg {
        Reg(Self::VECTOR + n)
    }

    /// The lane of a vector register that keeps a scalar one.
    pub const fn spilled(n: u16) -> Reg {
        Reg(Self::SPILLED + n)
    }

    /// A true or false per lane that no console register holds as such.
    pub const fn flag(n: u16) -> Reg {
        Reg(Self::FLAG + n)
    }

    pub fn is_vector(self) -> bool {
        (Self::VECTOR..Self::SPILLED).contains(&self.0)
    }

    pub fn is_scalar(self) -> bool {
        self.0 <= Self::SCC.0
    }

    pub fn is_spilled(self) -> bool {
        (Self::SPILLED..Self::FLAG).contains(&self.0)
    }

    pub fn is_flag(self) -> bool {
        self.0 >= Self::FLAG
    }
}

/// What does nothing to the values: waits, hints, counters.
const NOTHING: &[&str] = &[
    "s_nop", "s_waitcnt", "s_waitcnt_vmcnt", "s_waitcnt_expcnt", "s_waitcnt_lgkmcnt",
    "s_waitcnt_depctr", "s_wait_idle", "s_inst_prefetch", "s_clause", "s_setprio", "s_sleep", "s_ttracedata",
    "s_ttracedata_imm", "s_incperflevel", "s_decperflevel", "v_nop", "v_pipeflush", "v_clrexcp",
];

/// Scalar operations that also say whether the result is not zero, or carried.
const SETS_SCC: &[&str] = &[
    "add", "sub", "addc", "subb", "min", "max", "and", "or", "xor", "andn2", "orn2", "nand", "nor", "xnor", "lshl",
    "lshr", "ashr", "bfe", "absdiff", "lshl1", "lshl2", "lshl3", "lshl4", "not", "wqm", "bcnt0", "bcnt1",
    "quadmask", "abs",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Touched {
    pub reads: Vec<Reg>,
    pub writes: Vec<Reg>,
}

/// The registers an operand names. `lanes` is 2 where masks are 64 bits.
pub fn of(op: &Operand, lanes: u8) -> Vec<Reg> {
    run(op, lanes).collect()
}

/// The same: they always stand in a row.
fn run(op: &Operand, lanes: u8) -> impl Iterator<Item = Reg> + use<> {
    let (first, n) = match *op {
        Operand::Scalar { code: NULL, .. } => (Reg(0), 0),
        Operand::Scalar { code, dwords } => (Reg::scalar(code), dwords),
        Operand::Vector { reg, dwords } => (Reg::vector(reg), dwords),
        Operand::Const(251) => (Reg::scalar(VCC), lanes),
        Operand::Const(252) => (Reg::scalar(EXEC), lanes),
        Operand::Const(253) => (Reg::SCC, 1),
        Operand::Const(254) => (Reg::scalar(M0), 1),
        _ => (Reg(0), 0),
    };
    (first.0..first.0 + u16::from(n)).map(Reg)
}

/// `Ok(None)` for an instruction that does nothing to the values; `Err` names
/// one the reader has no rule for.
pub fn touched(inst: &Instruction, fields: &Fields, lanes: u8) -> Result<Option<Touched>, &'static str> {
    let name = inst.name().ok_or("an unknown instruction")?;
    if NOTHING.contains(&name) {
        return Ok(None);
    }
    let mut t = Touched::default();
    let exec = || (EXEC..EXEC + lanes).map(Reg::scalar);
    let read = |t: &mut Touched, op: &Operand| t.reads.extend(run(op, lanes));
    let write = |t: &mut Touched, op: &Operand| t.writes.extend(run(op, lanes));
    match fields {
        Fields::Sop { imm: Some(imm), .. } if name == "s_setreg_imm32_b32" && set_by_the_compiler(*imm) => return Ok(None),
        Fields::Sop { dst, src, .. } => {
            let no_rule = ["s_movrel", "s_subvector", "s_setreg", "s_getreg", "s_call", "s_rfe", "s_setpc", "s_swappc"];
            if no_rule.iter().any(|p| name.starts_with(p)) {
                return Err(name);
            }
            src.iter().for_each(|s| read(&mut t, s));
            if let Some(d) = dst {
                write(&mut t, d);
                if name.starts_with("s_bitset") || name.starts_with("s_cmov") || matches!(name, "s_addk_i32" | "s_mulk_i32") {
                    read(&mut t, d);
                }
            }
            if matches!(name, "s_addc_u32" | "s_subb_u32") || name.starts_with("s_cselect") || name.starts_with("s_cmov") {
                t.reads.push(Reg::SCC);
            }
            let masks = name.contains("saveexec") || name.contains("wrexec");
            if masks {
                t.reads.extend(exec());
                t.writes.extend(exec());
            }
            let scc = match inst.encoding {
                Encoding::Sopc => true,
                Encoding::Sopk => name.starts_with("s_cmpk_") || name == "s_addk_i32",
                _ => masks || SETS_SCC.contains(&name.split('_').nth(1).unwrap_or("")),
            };
            if scc {
                t.writes.push(Reg::SCC);
            }
        }
        Fields::Sopp { .. } => match name {
            "s_cbranch_scc0" | "s_cbranch_scc1" => t.reads.push(Reg::SCC),
            "s_cbranch_vccz" | "s_cbranch_vccnz" => t.reads.extend((VCC..VCC + lanes).map(Reg::scalar)),
            "s_cbranch_execz" | "s_cbranch_execnz" => t.reads.extend(exec()),
            "s_sendmsg" => t.reads.push(Reg::scalar(M0)),
            "s_endpgm" | "s_branch" | "s_barrier" | "s_code_end" => {}
            _ => return Err(name),
        },
        Fields::Smem { data, base, soffset, .. } => {
            if !name.contains("_load_") {
                return Err(name);
            }
            read(&mut t, base);
            read(&mut t, soffset);
            data.iter().for_each(|d| write(&mut t, d));
        }
        Fields::Valu(v) => {
            if ["v_movrelsd", "v_swaprel", "v_interp_p1lv", "v_div_"].iter().any(|p| name.starts_with(p)) {
                return Err(name);
            }
            // The array itself is not known before its number is.
            match name {
                "v_movrels_b32" => t.reads.push(Reg::scalar(M0)),
                "v_movreld_b32" => t.reads.extend(v.src.iter().flat_map(|s| run(s, lanes)).chain([Reg::scalar(M0)])),
                _ => v.src.iter().for_each(|s| read(&mut t, s)),
            }
            if name.starts_with("v_cmpx") {
                t.writes.extend(exec());
            } else if let Some(d) = v.dst.as_ref().filter(|_| name != "v_movreld_b32") {
                write(&mut t, d);
            }
            v.carry.iter().for_each(|c| write(&mut t, c));
            if name == "v_swap_b32" {
                write(&mut t, &v.src[0]);
            }
            let partial = v.sdwa.map_or(half_write(name), |s| s.dst_sel < 6 && s.dst_unused == 2);
            if let Some(d) = &v.dst
                && (partial || adds_to_result(name) || matches!(name, "v_swap_b32" | "v_writelane_b32"))
            {
                read(&mut t, d);
            }
            t.reads.extend(exec());
        }
        Fields::Ds { dst, addr, data, gds, .. } => {
            let no_rule = name.starts_with("ds_gws") || name.contains("addtid") || matches!(name, "ds_append" | "ds_consume" | "ds_ordered_count");
            if *gds || no_rule {
                return Err(name);
            }
            addr.iter().chain(data).for_each(|o| read(&mut t, o));
            dst.iter().for_each(|d| write(&mut t, d));
            // The other half of the register stays.
            if name.starts_with("ds_read") && name.contains("_d16") {
                dst.iter().for_each(|d| read(&mut t, d));
            }
            t.reads.extend(exec());
        }
        Fields::Buffer { .. } if name.ends_with("_inv") => return Ok(None),
        Fields::Buffer { data, addr, rsrc, soffset, offen, idxen, lds, cache, tfe, .. } => {
            if *lds || *tfe {
                return Err("a buffer read into group memory or with a residency word");
            }
            if *offen || *idxen {
                read(&mut t, addr);
            }
            read(&mut t, rsrc);
            read(&mut t, soffset);
            data.iter().for_each(|d| result(&mut t, name, d, cache.glc, lanes));
            t.reads.extend(exec());
        }
        Fields::Image { data, addr, rsrc, sampler, cache, tfe, lwe, .. } => {
            if *tfe || *lwe {
                return Err("an image read with a residency word");
            }
            addr.iter().chain([rsrc]).chain(sampler).for_each(|o| read(&mut t, o));
            result(&mut t, name, data, cache.glc, lanes);
            t.reads.extend(exec());
        }
        Fields::Vintrp { dst, src, .. } => {
            read(&mut t, src);
            if name == "v_interp_p2_f32" {
                read(&mut t, dst);
            }
            write(&mut t, dst);
            t.reads.extend(exec());
        }
        Fields::Exp { src, .. } => {
            src.iter().flatten().for_each(|s| read(&mut t, s));
            t.reads.extend(exec());
        }
        // Reads by address: of the program's own tables, and of the walk of a ray.
        Fields::Flat { dst: Some(dst), addr, data: None, saddr, lds: false, .. } if name.starts_with("global_load_") => {
            addr.iter().chain(saddr).for_each(|o| read(&mut t, o));
            write(&mut t, dst);
            t.reads.extend(exec());
        }
        Fields::Flat { .. } | Fields::Wave { .. } | Fields::Helper { .. } | Fields::Copy | Fields::Kill { .. } => return Err(name),
    }
    // Each once, where it stands first.
    let mut kept = 0;
    for n in 0..t.reads.len() {
        let r = t.reads[n];
        if !t.reads[..kept].contains(&r) {
            t.reads[kept] = r;
            kept += 1;
        }
    }
    t.reads.truncate(kept);
    Ok(Some(t))
}

/// Mode registers the compiler sets for itself: the scratch base, which no
/// program we read has a use for, and how a half between the vertices is
/// rounded.
fn set_by_the_compiler(which: u16) -> bool {
    const MODE_ROUND_HALVES: u16 = 1 | 2 << 6 | 1 << 11;
    const SCRATCH_LOW: u16 = 20;
    const SCRATCH_HIGH: u16 = 21;
    which == MODE_ROUND_HALVES || matches!(which & 63, SCRATCH_LOW | SCRATCH_HIGH)
}

/// The data register of a memory access: read by a store, written by a load,
/// both by an atomic that gives the old value back.
fn result(t: &mut Touched, name: &str, d: &Operand, glc: bool, lanes: u8) {
    let atomic = name.contains("_atomic_");
    let all = of(d, lanes);
    if atomic || name.contains("_store") {
        t.reads.extend(&all);
    }
    if atomic && glc {
        t.writes.extend(&all[..all.len() / if name.contains("cmpswap") { 2 } else { 1 }]);
    } else if !atomic && !name.contains("_store") {
        t.writes.extend(&all);
    }
}

/// The destination is an operand too.
pub fn adds_to_result(name: &str) -> bool {
    name.starts_with("v_fmac_") || name.starts_with("v_mac_")
}

/// Writes one 16-bit half and keeps the other.
pub fn half_write(name: &str) -> bool {
    if name.starts_with("v_pk_") || name.starts_with("v_cmp") || name.starts_with("v_pack") || name.starts_with("v_cvt_pk") || name.starts_with("v_interp_p1") {
        return false;
    }
    let ends = ["_f16", "_u16", "_i16", "_b16"].iter().any(|e| name.ends_with(e));
    name.starts_with("v_cvt_f16_") || ends && !name.starts_with("v_cvt_f32_") && !name.starts_with("v_mad_u32")
}
