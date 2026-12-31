// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! Site matchers for SDR-effects bridge hooks and film grain in composite and late composite.

use super::code::{Code, descriptor, find_cb_load, find_cb_load_reg, operands, read, s_load, scalar, unique, vreg};
use super::{Fields, FilmGrain, Inst, Place, Reg, SdrEffects, Value};

fn find_film_grain(
    code: &Code,
    params_desc_byte: i32,
    table: Option<[Value; 2]>,
) -> Result<Option<FilmGrain>, &'static str> {
    let Some((_, film_data, actual_table)) =
        find_cb_load_reg(code, params_desc_byte, "s_buffer_load_dwordx4", 0x90, table)
    else {
        return Ok(None);
    };
    let film_inst = code
        .insts()
        .find_map(|(_, _, inst, _)| {
            let (base, data) = s_load(inst, "s_buffer_load_dwordx4", 0x90)?;
            (data == film_data
                && descriptor(code, inst, base, params_desc_byte) == Some(actual_table))
            .then_some(inst)
        })
        .ok_or("film grain flags load vanished")?;
    let soft_light = film_inst
        .write(Reg::S(film_data + 2))
        .ok_or("film grain soft_light write")?;
    let overlay = film_inst
        .write(Reg::S(film_data + 3))
        .ok_or("film grain overlay write")?;
    let (blend_load, blend_data, _) =
        find_cb_load_reg(code, params_desc_byte, "s_buffer_load_dwordx8", 0x70, Some(actual_table))
            .ok_or("expected film grain blend load (0x70)")?;
    let (sb, grain_val, one_minus_2g) = unique(code.insts().filter_map(|(b, _, inst, t)| {
        if inst.name() != "v_fma_f32" {
            return None;
        }
        let ops = operands(t);
        if ops.len() != 4 || ops[2] != "-2.0" || ops[3] != "1.0" {
            return None;
        }
        let dst = vreg(ops[0])?;
        let grain = vreg(ops[1])?;
        Some((b, inst.read(Reg::V(grain))?, inst.write(Reg::V(dst))?))
    }))
    .ok_or("expected one film grain soft-light (1 - 2g) instruction")?;
    let reads_val = |inst: &Inst, val: Value| inst.reads.iter().any(|&(_, v)| v == val);
    let two_g = unique(
        code.p.blocks[sb]
            .insts
            .iter()
            .zip(&code.text[sb])
            .filter_map(|(inst, t)| {
                if inst.name() != "v_add_f32" {
                    return None;
                }
                let ops = operands(t);
                if ops.len() != 3 || ops[1] != ops[2] {
                    return None;
                }
                let dst = vreg(ops[0])?;
                let src = vreg(ops[1])?;
                (inst.read(Reg::V(src))? == grain_val).then_some(inst.write(Reg::V(dst))?)
            }),
    )
    .ok_or("expected one film grain soft-light (2g) instruction")?;
    let sqrts: Vec<_> = code.p.blocks[sb]
        .insts
        .iter()
        .zip(&code.text[sb])
        .enumerate()
        .filter_map(|(i, (inst, t))| {
            if inst.name() != "v_sqrt_f32" {
                return None;
            }
            let ops = operands(t);
            let dst = vreg(*ops.first()?)?;
            let src = vreg(*ops.get(1)?)?;
            Some(((sb, i), dst, inst.read(Reg::V(src))?))
        })
        .collect();
    let sqrts: [_; 3] = sqrts
        .try_into()
        .map_err(|_| "expected three film grain soft-light v_sqrt_f32 instructions")?;
    let darks: Vec<_> = code.p.blocks[sb]
        .insts
        .iter()
        .zip(&code.text[sb])
        .enumerate()
        .filter_map(|(i, (inst, t))| {
            if !matches!(inst.name(), "v_fma_f32" | "v_fmac_f32")
                || !reads_val(inst, one_minus_2g)
                || !reads_val(inst, two_g)
            {
                return None;
            }
            let ops = operands(t);
            let dst = vreg(*ops.first()?)?;
            let v1 = vreg(*ops.get(1)?).and_then(|r| inst.read(Reg::V(r)));
            let v2 = vreg(*ops.get(2)?).and_then(|r| inst.read(Reg::V(r)));
            let color_val = if v1 == Some(one_minus_2g) {
                v2?
            } else if v2 == Some(one_minus_2g) {
                v1?
            } else {
                return None;
            };
            Some(((sb, i), dst, one_minus_2g, color_val, two_g))
        })
        .collect();
    let darks: [_; 3] = darks
        .try_into()
        .map_err(|_| "expected three film grain soft-light dark-branch instructions")?;
    Ok(Some(FilmGrain {
        blend_load,
        strength_reg: blend_data + 4,
        compress_reg: blend_data + 6,
        soft_light,
        overlay,
        sqrts,
        darks,
    }))
}

pub(super) fn find_composite_sdr_effects(
    code: &Code,
    lut_sample: Option<Place>,
) -> Result<SdrEffects, &'static str> {
    let (_, use_luts, table) = find_cb_load(code, 0x540, "s_buffer_load_dword", 0x514, None)
        .ok_or("composite use_luts load (+0x540, 0x514) not found")?;
    let (vw_place, vw_data, _) =
        find_cb_load_reg(code, 0x540, "s_buffer_load_dwordx8", 0x230, Some(table))
            .ok_or("composite vignette white load (+0x540, 0x230) not found")?;
    let film_grain = find_film_grain(code, 0x540, Some(table))?;
    let exp_place = unique(code.insts().filter_map(|(eb, ei, inst, _)| {
        matches!(inst.fields, Fields::Exp { target: 0, .. }).then_some((eb, ei))
    }))
    .ok_or("expected one color export 0 in composite")?;
    let composite_decode = unique(code.insts().filter_map(|(b, i, inst, t)| {
        if inst.name() != "v_mul_legacy_f32" {
            return None;
        }
        let ops = operands(t);
        if ops.len() != 3 || ops[1] != "lit(0x3f372474)" {
            return None;
        }
        if !code.dominates((b, i), exp_place) {
            return None;
        }
        if let Some(lut) = lut_sample
            && (code.dominates((b, i), lut) || b <= lut.0)
        {
            return None;
        }
        let acc_reg = vreg(ops[0])?;
        let g_acc = inst.write(Reg::V(acc_reg))?;
        let g_val = read(inst, vreg(ops[2])?)?;
        let block = &code.p.blocks[b];
        let texts = &code.text[b];
        let (j, r_val, rg_acc) = ((i + 1)..block.insts.len()).find_map(|j| {
            let inst_r = &block.insts[j];
            let ops_r = operands(&texts[j]);
            if inst_r.name() != "v_fmac_f32"
                || ops_r.len() != 3
                || ops_r[0] != ops[0]
                || ops_r[1] != "lit(0x3e59999a)"
                || inst_r.read(Reg::V(acc_reg)) != Some(g_acc)
            {
                return None;
            }
            Some((j, read(inst_r, vreg(ops_r[2])?)?, inst_r.write(Reg::V(acc_reg))?))
        })?;
        let (k, b_val) = ((j + 1)..block.insts.len()).find_map(|k| {
            let inst_b = &block.insts[k];
            let ops_b = operands(&texts[k]);
            if inst_b.name() != "v_fmac_f32"
                || ops_b.len() != 3
                || ops_b[0] != ops[0]
                || ops_b[1] != "lit(0x3d93a92a)"
                || inst_b.read(Reg::V(acc_reg)) != Some(rg_acc)
            {
                return None;
            }
            Some((k, read(inst_b, vreg(ops_b[2])?)?))
        })?;
        if [r_val, g_val, b_val]
            .iter()
            .any(|v| code.defs.get(v).is_some_and(|&(db, di)| db == b && di >= i && di <= k))
        {
            return None;
        }
        Some(((b, i), [r_val, g_val, b_val]))
    }))
    .ok_or("expected one post-LUT ComputeExposureLuminance before dither in composite")?;
    Ok(SdrEffects {
        use_luts: Some(use_luts),
        vig_white: (vw_place, vw_data + 6),
        film_grain,
        composite_decode: Some(composite_decode),
        late_encode: None,
        late_export: None,
    })
}

pub(super) fn find_late_composite_sdr_effects(code: &Code) -> Result<SdrEffects, &'static str> {
    let (vw_place, vw_data, table) =
        find_cb_load_reg(code, 0x80, "s_buffer_load_dwordx8", 0x230, None)
            .ok_or("late composite vignette white load (+0x80, 0x230) not found")?;
    let film_grain = find_film_grain(code, 0x80, Some(table))?
        .ok_or("expected film grain in PS_LateComposite")?;
    let late_encode = unique(code.insts().filter_map(|(b, i, inst, t)| {
        let Fields::Image {
            rsrc,
            dim: 1,
            dmask: 0xf,
            ..
        } = inst.fields
        else {
            return None;
        };
        if inst.name() != "image_sample"
            || descriptor(code, inst, scalar(rsrc)?, 0x40) != Some(table)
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
    .ok_or("expected one 2D scene sample (+0x40) in PS_LateComposite")?;
    let late_export = unique(code.insts().filter_map(|(eb, ei, inst, _)| {
        matches!(inst.fields, Fields::Exp { target: 0, .. }).then_some((eb, ei))
    }))
    .ok_or("expected one color export 0 in PS_LateComposite")?;
    Ok(SdrEffects {
        use_luts: None,
        vig_white: (vw_place, vw_data + 6),
        film_grain: Some(film_grain),
        composite_decode: None,
        late_encode: Some(late_encode),
        late_export: Some(late_export),
    })
}
