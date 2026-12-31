// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! Site matchers for composite, output blit, dynamic gradient, and bilateral grid passes.

use super::code::{Code, descriptor, find_cb_load, find_cb_load_reg, operands, read, s_load, unique, vreg};
use super::{BLITS, Blit, CompositeEffects, DynamicGradient, Fields, Inst, LocalExposure, Place, Reg, Site, Value};

/// The composite's vignette: the instruction (block, place) that makes its strength and the
/// register it writes. The join scales it by the layer's vignette setting (`LARP_HDR_VIGNETTE`).
///
/// The shape: an `image_sample` of one channel (`dmask:0x8`) of a 1-D texture into a register,
/// and the first `v_mul_legacy_f32 d, sN, src` reading that register after it in its block
/// (`PS_Composite*` writes `d == src`; `PS_LateComposite` writes a different register).
pub(super) fn find_vignette(code: &Code) -> Result<(usize, usize, u8), &'static str> {
    unique(code.insts().filter_map(|(b, i, inst, t)| {
        if inst.name() != "v_mul_legacy_f32" {
            return None;
        }
        let o = operands(t);
        let [dest, scale, source] = o[..] else {
            return None;
        };
        if !scale.starts_with('s') {
            return None;
        }
        let dst_reg = vreg(dest)?;
        let src_reg = vreg(source)?;
        let &(sb, si) = code.defs.get(&inst.read(Reg::V(src_reg))?)?;
        let sample = &code.p.blocks[sb].insts[si];
        (code.dominates((sb, si), (b, i))
            && sample.name() == "image_sample"
            && matches!(
                sample.fields,
                Fields::Image {
                    dim: 0,
                    dmask: 8,
                    ..
                }
            ))
        .then_some((b, i, dst_reg))
    }))
    .ok_or("expected one vignette mask")
}

/// The composite's second vignette mask: the instruction (block, place) that makes it and its register.
///
/// The shape, as in 7c649c422f6208e4 (0x984 to 0x9b0): `v_mul_legacy_f32 d, sN, d`, then three
/// `v_fma_f32 t, c, x, -x` (a colour times a tint, less itself), then three
/// `v_fma_f32 y, t, d, x` or `v_fmac_f32 x, t, d` (that much of the tint, by the strength).
pub(super) fn find_tint(code: &Code) -> Result<(usize, usize, u8), &'static str> {
    let mut found = None;
    for (b, texts) in code.text.iter().enumerate() {
        let insts = &code.p.blocks[b].insts;
        for i in 0..texts.len().saturating_sub(6) {
            let o = operands(&texts[i]);
            if !(texts[i].starts_with("v_mul_legacy_f32 ")
                && o.len() == 3
                && o[0] == o[2]
                && o[1].starts_with('s'))
            {
                continue;
            }
            let d = o[0];
            let Some(r) = vreg(d) else { continue };
            let Some(strength) = insts[i].write(Reg::V(r)) else {
                continue;
            };
            let mut tints: Vec<_> = (1..=3)
                .filter_map(|k| {
                    let a = operands(&texts[i + k]);
                    if !texts[i + k].starts_with("v_fma_f32 ")
                        || a.len() != 4
                        || a[3].strip_prefix('-') != Some(a[2])
                    {
                        return None;
                    }
                    let reg = Reg::V(vreg(a[0])?);
                    Some((reg, insts[i + k].write(reg)?))
                })
                .collect();
            let blends = tints.len() == 3
                && (4..=6).all(|k| {
                    let a = operands(&texts[i + k]);
                    let inst = &insts[i + k];
                    if !matches!(inst.name(), "v_fma_f32" | "v_fmac_f32")
                        || a.len() < 3
                        || a[2] != d
                        || inst.read(Reg::V(r)) != Some(strength)
                    {
                        return false;
                    }
                    let Some(reg) = vreg(a[1]).map(Reg::V) else {
                        return false;
                    };
                    let Some(index) = tints
                        .iter()
                        .position(|&(tr, v)| reg == tr && inst.read(tr) == Some(v))
                    else {
                        return false;
                    };
                    tints.swap_remove(index);
                    true
                });
            if blends {
                if found.is_some() {
                    return Err("the HDR join: two tints of the shape");
                }
                found = Some((b, i, r));
            }
        }
    }
    found.ok_or("the HDR join: no tint of the shape")
}

pub(super) fn find_blit(code: &Code, hash: u64) -> Result<Blit, &'static str> {
    let (mode_place, mode, table) = find_cb_load(code, 0, "s_buffer_load_dwordx2", 0x58, None)
        .ok_or("output mode does not come from the display view")?;
    // Calibration and display controls come from different entries in that same table.
    if !code.insts().any(|(_, _, inst, _)| {
        s_load(inst, "s_load_dwordx4", 0x60)
            .or_else(|| s_load(inst, "s_load_dwordx8", 0x60))
            .is_some_and(|(base, _)| {
                [inst.read(Reg::S(base)), inst.read(Reg::S(base + 1))] == table.map(Some)
            })
    }) {
        return Err("output display and calibration views do not share a table");
    }
    let (shoulder, reg) = unique(code.insts().filter_map(|(b, i, inst, t)| {
        if inst.name() != "v_mul_legacy_f32" || !code.dominates(mode_place, (b, i)) {
            return None;
        }
        let reg = vreg(*operands(t).first()?)?;
        let factor = inst.write(Reg::V(reg))?;
        let next = code.p.blocks[b].insts.get(i + 1..i + 4)?;
        next.iter()
            .all(|n| {
                n.name() == "v_mul_legacy_f32"
                    && n.read(Reg::V(reg)) == Some(factor)
                    && n.write(Reg::V(reg)).is_none()
            })
            .then_some(((b, i), reg))
    }))
    .ok_or("expected one output shoulder")?;
    let brightness = find_blit_brightness(code, table, mode_place);
    if hash == BLITS[0] && brightness.is_none() {
        return Err("expected output brightness mapping");
    }
    Ok(Blit {
        shoulder,
        reg,
        mode,
        brightness,
    })
}

fn find_blit_brightness(
    code: &Code,
    table: [Value; 2],
    mode_place: Place,
) -> Option<[(Place, u8, Value); 3]> {
    let (_, pivot, _) = find_cb_load(code, 0x60, "s_buffer_load_dword", 0x78, Some(table))?;
    let (_, input_scale, _) = find_cb_load(code, 0x60, "s_buffer_load_dword", 0x8c, Some(table))?;
    let (_, output_scale, _) = find_cb_load(code, 0x60, "s_buffer_load_dword", 0x94, Some(table))?;
    let reads_val = |inst: &Inst, val: Value| inst.reads.iter().any(|&(_, v)| v == val);
    let mut found = Vec::with_capacity(3);
    for (_, _, inst, t) in code.insts() {
        if inst.name() != "v_fma_f32" || !reads_val(inst, input_scale) || !reads_val(inst, pivot) {
            continue;
        }
        let ops = operands(t);
        if ops.len() != 4 || !ops[3].starts_with('-') {
            continue;
        }
        let dst1 = vreg(ops[0])?;
        let fma1_out = inst.write(Reg::V(dst1))?;
        let raw_op = [ops[1], ops[2]].into_iter().find(|o| o.starts_with('v'))?;
        let raw_val = read(inst, vreg(raw_op)?)?;
        let fma2_out = unique(code.insts().filter_map(|(_, _, n, nt)| {
            if n.name() != "v_fma_f32"
                || !reads_val(n, fma1_out)
                || !reads_val(n, output_scale)
                || !reads_val(n, pivot)
            {
                return None;
            }
            let nops = operands(nt);
            if nops.len() != 4 || nops[3].starts_with('-') {
                return None;
            }
            n.write(Reg::V(vreg(nops[0])?))
        }))?;
        let max_site = unique(code.insts().filter_map(|(mb, mi, m, mt)| {
            if m.name() != "v_max_f32"
                || !reads_val(m, fma2_out)
                || !code.dominates(mode_place, (mb, mi))
            {
                return None;
            }
            let mops = operands(mt);
            if mops.len() != 3 || mops[1] != "0" {
                return None;
            }
            Some(((mb, mi), vreg(mops[0])?, raw_val))
        }))?;
        found.push(max_site);
    }
    <[_; 3]>::try_from(found).ok()
}

pub(super) fn find(code: &Code) -> Result<(Site, [Place; 3]), &'static str> {
    let p = code.p;
    let mut found = None;
    let mut scaled = Vec::with_capacity(3);
    for (b, texts) in code.text.iter().enumerate() {
        scaled.clear();
        for (i, t) in texts.iter().enumerate() {
            let inst = &p.blocks[b].insts[i];
            if inst.name() == "v_mul_legacy_f32" {
                let a = operands(t);
                if a.len() == 3 && a[1] == "lit(0x41600000)" {
                    let d = vreg(a[0]).ok_or("grading scale destination is not a register")?;
                    scaled.push(
                        inst.write(Reg::V(d))
                            .ok_or("grading scale is not written")?,
                    );
                }
            }
            if let Fields::Image { dim, .. } = inst.fields {
                if inst.name() == "image_sample_lz" && dim == 2 && scaled.len() == 3 {
                    if found.is_some() {
                        return Err("expected one grading LUT sample");
                    }
                    found = Some((b, i, [scaled[0], scaled[1], scaled[2]]));
                }
                scaled.clear();
            }
        }
    }
    let (sb, si, scaled) = found.ok_or("the HDR join: no sample of the grading LUT's shape")?;
    let sample = &p.blocks[sb].insts[si];
    let stext = sample.machine.text(p.wave64);
    // (`image_sample_lz v[14:16], v[10:12], ...`: the coordinates' first register)
    let coord = operands(&stext)
        .get(1)
        .and_then(|c| c.strip_prefix("v["))
        .and_then(|c| c.split(':').next())
        .and_then(|n| n.parse::<u8>().ok())
        .ok_or("the HDR join: the LUT's coordinates")?;
    let fma = p.blocks[sb].insts[..si]
        .iter()
        .rev()
        .find(|x| x.write(Reg::V(coord)).is_some())
        .ok_or("the HDR join: the LUT's first coordinate is not made in the sample's block")?;
    let ftext = fma.machine.text(p.wave64);
    let fa = operands(&ftext);
    if !(ftext.starts_with("v_fma_f32 ") && fa.len() == 4) {
        return Err("the HDR join: the LUT's first coordinate is not a multiply-add");
    }
    let lut_scale = vreg(fa[1])
        .and_then(|r| read(fma, r))
        .ok_or("the HDR join: the coordinate's scale")?;
    let lut_offset = vreg(fa[3])
        .and_then(|r| read(fma, r))
        .ok_or("the HDR join: the coordinate's offset")?;
    // The ungraded picture: the adds of 0.003105..., as they come: red, blue, green.
    let mut adds = Vec::with_capacity(3);
    let mut dominators = vec![sb];
    while let Some(&last) = dominators.last() {
        let parent = code.idoms[last];
        if parent == last || parent == usize::MAX {
            break;
        }
        dominators.push(parent);
    }
    for b in dominators.into_iter().rev() {
        let end = if b == sb { si } else { code.text[b].len() };
        for (i, t) in code.text[b][..end].iter().enumerate() {
            let a = operands(t);
            if t.starts_with("v_add_f32 ") && a.len() == 3 && a[1] == "lit(0x3b4b7e21)" {
                let inst = &p.blocks[b].insts[i];
                adds.push((
                    (b, i),
                    vreg(a[2])
                        .and_then(|r| read(inst, r))
                        .ok_or("ungraded input is not a register")?,
                ));
            }
        }
    }
    let [(r, red), (b, blue), (g, green)] = adds[..] else {
        return Err("expected three dominating ungraded inputs");
    };
    Ok((
        Site {
            sample: (sb, si),
            ungraded: [red, green, blue],
            grade_log: scaled,
            lut_scale,
            lut_offset,
            hdr_flag: None,
        },
        [r, g, b],
    ))
}

/// Matches the 6 `v_mul_legacy_f32` instructions immediately before a branch that compute
/// `tmp[c] = scene[c] * gv[c]` and `out[c] = tmp[c] * gh[c]`.
fn find_dynamic_gradient(code: &Code) -> Result<DynamicGradient, &'static str> {
    let is_grad_curve = |v: Value| -> bool {
        let Some(&(db, di)) = code.defs.get(&v) else {
            return false;
        };
        let d = &code.p.blocks[db].insts[di];
        if d.name() != "v_fmac_f32" {
            return false;
        }
        d.reads.iter().any(|&(_, rv)| {
            code.defs.get(&rv).is_some_and(|&(sb, si)| {
                let s = &code.p.blocks[sb].insts[si];
                s.name() == "v_sub_f32"
                    && s.reads.iter().any(|&(_, sv)| {
                        code.defs
                            .get(&sv)
                            .is_some_and(|&(fb, fi)| code.p.blocks[fb].insts[fi].name() == "v_fmac_f32")
                    })
            })
        })
    };
    let mut found = Vec::new();
    for (b, texts) in code.text.iter().enumerate() {
        let insts = &code.p.blocks[b].insts;
        for (k, inst) in insts.iter().enumerate() {
            if inst.name() != "v_mul_legacy_f32" {
                continue;
            }
            let ops = operands(&texts[k]);
            if ops.len() != 3 {
                continue;
            }
            let (Some(dr), Some(ar), Some(cr)) = (vreg(ops[0]), vreg(ops[1]), vreg(ops[2])) else {
                continue;
            };
            let (Some(av), Some(cv)) = (inst.read(Reg::V(ar)), inst.read(Reg::V(cr))) else {
                continue;
            };
            // Check whether one operand is `tmp = scene * gv` and the other is `gh`.
            let candidate = [(av, cv), (cv, av)].into_iter().find_map(|(tmp_v, gh_v)| {
                if !is_grad_curve(gh_v) {
                    return None;
                }
                let &(tb, ti) = code.defs.get(&tmp_v)?;
                let t_inst = &code.p.blocks[tb].insts[ti];
                if t_inst.name() != "v_mul_legacy_f32" {
                    return None;
                }
                let t_ops = operands(&code.text[tb][ti]);
                if t_ops.len() != 3 {
                    return None;
                }
                let (tar, tcr) = (vreg(t_ops[1])?, vreg(t_ops[2])?);
                let (tav, tcv) = (t_inst.read(Reg::V(tar))?, t_inst.read(Reg::V(tcr))?);
                if is_grad_curve(tav) && !is_grad_curve(tcv) {
                    Some((tcv, tav, gh_v))
                } else if is_grad_curve(tcv) && !is_grad_curve(tav) {
                    Some((tav, tcv, gh_v))
                } else {
                    None
                }
            });
            if let Some((scene, gv, gh)) = candidate {
                found.push(((b, k), dr, scene, gv, gh));
            }
        }
    }
    let muls: [_; 3] = found
        .try_into()
        .map_err(|_| "expected dynamic gradient multiply block")?;
    Ok(DynamicGradient { muls })
}

fn find_clamped_fma_reading_pair(
    code: &Code,
    desc_byte: i32,
    load_byte: i32,
    table: [Value; 2],
) -> Option<(Place, u8)> {
    let (_, data, _) =
        find_cb_load_reg(code, desc_byte, "s_buffer_load_dwordx2", load_byte, Some(table))?;
    let load_inst = code.insts().find_map(|(_, _, inst, _)| {
        let (base, d) = s_load(inst, "s_buffer_load_dwordx2", load_byte)?;
        (d == data && descriptor(code, inst, base, desc_byte) == Some(table)).then_some(inst)
    })?;
    let s0 = load_inst.write(Reg::S(data))?;
    let s1 = load_inst.write(Reg::S(data + 1))?;
    unique(code.insts().filter_map(|(b, i, inst, t)| {
        if inst.name() != "v_fma_f32" || !t.ends_with(" clamp") {
            return None;
        }
        let reads0 = inst.reads.iter().any(|&(_, v)| v == s0);
        let reads1 = inst.reads.iter().any(|&(_, v)| v == s1);
        if !reads0 || !reads1 {
            return None;
        }
        let dst = vreg(*operands(t).first()?)?;
        Some(((b, i), dst))
    }))
}

fn find_vignette_mask_mul(
    code: &Code,
    desc_byte: i32,
    load_byte: i32,
    table: [Value; 2],
) -> Option<(Place, u8)> {
    let (_, intensity, _) =
        find_cb_load(code, desc_byte, "s_buffer_load_dword", load_byte, Some(table))?;
    code.insts().find_map(|(b, i, inst, t)| {
        if inst.name() != "v_mul_legacy_f32" {
            return None;
        }
        if !inst.reads.iter().any(|&(_, v)| v == intensity) {
            return None;
        }
        let ops = operands(t);
        let [dest, scale, _] = ops[..] else {
            return None;
        };
        scale.starts_with('s').then_some(((b, i), vreg(dest)?))
    })
}

pub(super) fn find_bilateral_vignette(code: &Code) -> Result<(usize, usize, u8), &'static str> {
    let (_, _, table) = find_cb_load(code, 0x80, "s_buffer_load_dwordx2", 0, None)
        .ok_or("bilateral grid bloom load (+0x80, 0x00) not found")?;
    let ((b, i), reg) = find_vignette_mask_mul(code, 0x80, 0x2c, table)
        .ok_or("expected bilateral grid vignette mask multiply")?;
    Ok((b, i, reg))
}

pub(super) fn find_bilateral_effects(code: &Code) -> Result<CompositeEffects, &'static str> {
    let (_, _, table) = find_cb_load_reg(code, 0x80, "s_buffer_load_dwordx2", 0, None)
        .ok_or("bilateral grid bloom load (+0x80, 0x00) not found")?;
    let dynamic_gradient = find_dynamic_gradient(code)?;
    let bloom_weight = find_clamped_fma_reading_pair(code, 0x80, 0, table)
        .ok_or("expected bilateral grid bloom weight v_fma_f32 clamp")?;
    Ok(CompositeEffects {
        dynamic_gradient,
        bloom_weight,
        bloom_vignette: None,
        lens_flare: None,
        local_exposure: None,
        scotopic_weight: None,
    })
}

pub(super) fn find_composite_effects(code: &Code) -> Result<CompositeEffects, &'static str> {
    let (_, _, table) = find_cb_load(code, 0x540, "s_buffer_load_dword", 0x514, None)
        .ok_or("composite use_luts load (+0x540, 0x514) not found")?;
    let dynamic_gradient = find_dynamic_gradient(code)?;
    let bloom_weight = find_clamped_fma_reading_pair(code, 0x540, 0x50, table)
        .ok_or("expected composite bloom weight v_fma_f32 clamp")?;
    let bloom_vignette = find_vignette_mask_mul(code, 0x540, 0x26c, table);
    let lens_flare =
        find_cb_load_reg(code, 0x540, "s_buffer_load_dwordx2", 0x40, Some(table))
            .map(|(p, d, _)| (p, d));
    let local_exposure =
        find_cb_load_reg(code, 0x540, "s_buffer_load_dwordx4", 0x3c4, Some(table))
            .map(|(load, d, _)| LocalExposure {
                load,
                regs: [d, d + 1, d + 2],
            })
            .or_else(|| {
                find_cb_load_reg(code, 0x540, "s_buffer_load_dwordx4", 0x3c0, Some(table)).map(
                    |(load, d, _)| LocalExposure {
                        load,
                        regs: [d + 1, d + 2, d + 3],
                    },
                )
            });
    let scotopic_weight = find_clamped_fma_reading_pair(code, 0x540, 0x460, table);
    Ok(CompositeEffects {
        dynamic_gradient,
        bloom_weight,
        bloom_vignette,
        lens_flare,
        local_exposure,
        scotopic_weight,
    })
}
