// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! Site matchers for LUT baker, UI blit, calibration, screenshot, and UI blur passes.

use super::code::{Code, descriptor, find_cb_load, operands, read, s_load, sample_2d_rgb, scalar, unique, vreg};
use super::{Calibration, Fields, Inst, LutBaker, Reg, Screenshot, UiBlit, UiBlur, Value};

pub(super) fn find_lut_baker(code: &Code) -> Result<LutBaker, &'static str> {
    let (lut_site, _, lut_table) = find_cb_load(code, 0x40, "s_buffer_load_dword", 0, None)
        .ok_or("LUT baker coding buffer load (+0x40, 0) not found")?;
    let (params_site, _, _) =
        find_cb_load(code, 0x00, "s_buffer_load_dwordx4", 0x134, Some(lut_table))
            .ok_or("LUT baker parameter buffer load (+0x00, 0x134) not found")?;
    let store_site = unique(code.insts().filter_map(|(b, i, inst, _)| {
        let Fields::Image {
            rsrc,
            dim: 2,
            dmask: 0xf,
            ..
        } = inst.fields
        else {
            return None;
        };
        if inst.name() != "image_store" {
            return None;
        }
        let actual = descriptor(code, inst, scalar(rsrc)?, 0x20)?;
        (actual == lut_table).then_some((b, i))
    }))
    .ok_or("expected one 3D image_store (+0x20) in LUT baker")?;
    let gamut_compress = code.insts().any(|(_, _, inst, _)| {
        s_load(inst, "s_buffer_load_dwordx8", 0x10).is_some_and(|(base, _)| {
            descriptor(code, inst, base, 0x40) == Some(lut_table)
        })
    });
    Ok(LutBaker {
        params_site,
        lut_site,
        store_site,
        gamut_compress,
    })
}

pub(super) fn find_ui_blit(code: &Code) -> Result<UiBlit, &'static str> {
    let (_, _, table) = find_cb_load(code, 0x40, "s_buffer_load_dword", 0x78, None)
        .ok_or("UI blit pivot load (+0x40, 0x78) not found")?;
    if find_cb_load(code, 0x40, "s_buffer_load_dword", 0x8c, Some(table)).is_none()
        || find_cb_load(code, 0x40, "s_buffer_load_dword", 0x94, Some(table)).is_none()
    {
        return Err("UI blit scale loads (+0x40, 0x8c/0x94) not found");
    }
    let (scale, reg) = unique(code.insts().filter_map(|(b, i, inst, t)| {
        if inst.name() != "v_mul_legacy_f32" {
            return None;
        }
        let reg = vreg(*operands(t).first()?)?;
        let factor = inst.write(Reg::V(reg))?;
        let end = (i + 5).min(code.p.blocks[b].insts.len());
        let mut uses = 0;
        for n in &code.p.blocks[b].insts[i + 1..end] {
            if n.write(Reg::V(reg)).is_some() {
                return None;
            }
            if n.name() == "v_mul_legacy_f32" && n.read(Reg::V(reg)) == Some(factor) {
                uses += 1;
            }
        }
        (uses == 3).then_some(((b, i), reg))
    }))
    .ok_or("expected one UI blit inverse brightness scale")?;
    Ok(UiBlit { scale, reg })
}

pub(super) fn find_calibration(code: &Code) -> Result<Calibration, &'static str> {
    let (params_site, _, table) =
        find_cb_load(code, 0x00, "s_buffer_load_dwordx4", 0x134, None)
            .ok_or("calibration params load (+0x00, 0x134) not found")?;
    let (sample, scene) = sample_2d_rgb(code, table, 0x20)
        .ok_or("expected one 2D scene sample (+0x20) in calibration pass")?;
    Ok(Calibration {
        params_site,
        sample,
        scene,
    })
}

pub(super) fn find_screenshot(code: &Code) -> Result<Screenshot, &'static str> {
    let (_, _, table) = find_cb_load(code, 0x20, "s_buffer_load_dword", 0x78, None)
        .ok_or("screenshot pivot load (+0x20, 0x78) not found")?;
    if find_cb_load(code, 0x20, "s_buffer_load_dword", 0x8c, Some(table)).is_none()
        || find_cb_load(code, 0x20, "s_buffer_load_dword", 0x94, Some(table)).is_none()
    {
        return Err("screenshot scale loads (+0x20, 0x8c/0x94) not found");
    }
    let (sample, frame) = sample_2d_rgb(code, table, 0x00)
        .ok_or("expected one 2D frame sample (+0x00) in screenshot pass")?;
    Ok(Screenshot { sample, frame })
}

pub(super) fn find_ui_blur(code: &Code) -> Result<UiBlur, &'static str> {
    let (desc_vals, gamma) = unique(code.insts().filter_map(|(_, _, inst, _)| {
        let (base, data) = s_load(inst, "s_buffer_load_dwordx4", 0x20)?;
        let desc = (0..4)
            .map(|n| inst.read(Reg::S(base + n)))
            .collect::<Option<Vec<_>>>()?;
        let desc: [Value; 4] = desc.try_into().ok()?;
        let &(db, di) = code.defs.get(&desc[0])?;
        let dload = &code.p.blocks[db].insts[di];
        if !matches!(dload.name(), "s_load_dwordx4" | "s_load_dwordx8") {
            return None;
        }
        Some((desc, inst.write(Reg::S(data + 3))?))
    }))
    .ok_or("expected one UI blur tone-map constant load (0x20)")?;
    let (scale, contrast, pivot) = unique(code.insts().filter_map(|(_, _, inst, _)| {
        let (base, data) = s_load(inst, "s_buffer_load_dwordx4", 0x34)?;
        let actual: [Value; 4] = (0..4)
            .map(|n| inst.read(Reg::S(base + n)))
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        if actual != desc_vals {
            return None;
        }
        Some((
            inst.write(Reg::S(data))?,
            inst.write(Reg::S(data + 1))?,
            inst.write(Reg::S(data + 2))?,
        ))
    }))
    .ok_or("expected one UI blur grade constant load (0x34)")?;
    let reads_val = |inst: &Inst, val: Value| inst.reads.iter().any(|&(_, v)| v == val);
    let mut r = None;
    let mut g = None;
    let mut b = None;
    for (_, _, inst, t) in code.insts() {
        if inst.name() != "v_fma_f32" || !reads_val(inst, scale) || !reads_val(inst, pivot) {
            continue;
        }
        let ops = operands(t);
        if ops.len() != 4 || !ops[3].starts_with('-') {
            continue;
        }
        let dst1 = vreg(ops[0]).ok_or("UI blur fma1 dst")?;
        let fma1_out = inst.write(Reg::V(dst1)).ok_or("UI blur fma1 out")?;
        let raw_op = [ops[1], ops[2]]
            .into_iter()
            .find(|o| o.starts_with('v'))
            .ok_or("UI blur raw input")?;
        let raw_val = read(inst, vreg(raw_op).ok_or("UI blur raw vreg")?)
            .ok_or("UI blur raw value")?;
        let fma2_out = unique(code.insts().filter_map(|(_, _, n, nt)| {
            if n.name() != "v_fma_f32"
                || !reads_val(n, fma1_out)
                || !reads_val(n, contrast)
                || !reads_val(n, pivot)
            {
                return None;
            }
            let nops = operands(nt);
            if nops.len() != 4 || nops[3].starts_with('-') {
                return None;
            }
            n.write(Reg::V(vreg(nops[0])?))
        }))
        .ok_or("UI blur fma2 not unique")?;
        let max_out = unique(code.insts().filter_map(|(_, _, m, mt)| {
            if m.name() != "v_max_f32" || !reads_val(m, fma2_out) {
                return None;
            }
            let mops = operands(mt);
            if mops.len() != 3 || mops[1] != "0" {
                return None;
            }
            m.write(Reg::V(vreg(mops[0])?))
        }))
        .ok_or("UI blur max not unique")?;
        let weight = unique(code.insts().filter_map(|(_, _, l, lt)| {
            if !matches!(l.name(), "v_mul_legacy_f32" | "v_fmac_f32") || !reads_val(l, max_out) {
                return None;
            }
            let lops = operands(lt);
            matches!(
                lops.get(1).copied(),
                Some("lit(0x3e8b6190)" | "lit(0x3f2c909e)" | "lit(0x3d5be98b)")
            )
            .then_some(lops[1])
        }))
        .ok_or("UI blur luminance weight not found")?;
        match weight {
            "lit(0x3e8b6190)" if r.is_none() => r = Some(raw_val),
            "lit(0x3f2c909e)" if g.is_none() => g = Some(raw_val),
            "lit(0x3d5be98b)" if b.is_none() => b = Some(raw_val),
            _ => return Err("duplicate or unexpected UI blur channel weight"),
        }
    }
    let export = unique(code.insts().filter_map(|(eb, ei, inst, _)| {
        matches!(inst.fields, Fields::Exp { target: 0, .. }).then_some((eb, ei))
    }))
    .ok_or("expected one color export 0 in UI blur pass")?;
    Ok(UiBlur {
        export,
        ap1: [
            r.ok_or("UI blur missing red channel")?,
            g.ok_or("UI blur missing green channel")?,
            b.ok_or("UI blur missing blue channel")?,
        ],
        gamma,
    })
}
