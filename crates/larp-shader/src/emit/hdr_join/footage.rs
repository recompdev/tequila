// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! Footage blend shader table: `(blake3_hash, layout_flags, blend_mode)` sorted by hash.
//! `layout_flags`: bits 0..3 = texture layout (0..=4), bit 4 = entity-masked output.

use super::code::{Code, operands, s_load, unique};
use super::{Fields, Footage, Place, Reg, Value};



pub(super) fn find_footage(code: &Code, layout_flags: u8, mode: u8) -> Result<Footage, &'static str> {
    let tex_set = layout_flags & 0x0f;
    let has_entity_mask = layout_flags & 0x10 != 0;
    let parse_vreg = |s: &str| s.strip_prefix('v').and_then(|n| n.parse::<u8>().ok());
    let mut phis: std::collections::HashMap<Value, Vec<Value>> = std::collections::HashMap::default();
    for block in &code.p.blocks {
        for phi in &block.phis {
            phis.insert(phi.value, phi.args.clone());
        }
    }
    let trace_copy = |mut v: Value| -> Value {
        for _ in 0..4 {
            let Some(&(db, di)) = code.defs.get(&v) else { break };
            let inst = &code.p.blocks[db].insts[di];
            if inst.name() == "v_mov_b32"
                && let Some(src) = operands(&code.text[db][di]).get(1).copied().and_then(parse_vreg)
                && let Some(sv) = inst.read(Reg::V(src))
            {
                v = sv;
            } else {
                break;
            }
        }
        v
    };
    let matches_luma = |v: Value, target: Value| -> bool {
        let mut stack = vec![(v, 0u8)];
        while let Some((cur, depth)) = stack.pop() {
            if cur == target {
                return true;
            }
            if depth >= 4 {
                continue;
            }
            let c2 = trace_copy(cur);
            if c2 == target {
                return true;
            }
            if let Some(args) = phis.get(&c2) {
                for &a in args {
                    stack.push((a, depth + 1));
                }
            }
        }
        false
    };

    let (mode_samplers, is_hdr_reg) = unique(code.insts().filter_map(|(b, i, inst, _)| {
        let (_, data) = s_load(inst, "s_buffer_load_dwordx4", 0x190)?;
        Some(((b, i), data))
    }))
    .ok_or("footage mode/samplers load (0x190) not found")?;

    let white_load = code
        .insts()
        .find_map(|(b, i, inst, _)| {
            s_load(inst, "s_buffer_load_dword", 0x1a8).map(|_| (b, i))
        })
        .ok_or("footage reference white load (0x1a8) not found")?;

    let blend_alpha = unique(code.p.blocks[0].insts.iter().enumerate().filter_map(|(i, inst)| {
        if inst.name() != "v_cmpx_ge_f32" {
            return None;
        }
        let ops = operands(&code.text[0][i]);
        let [_, src0, src1] = ops[..] else {
            return None;
        };
        if src0 != "0" {
            return None;
        }
        inst.read(Reg::V(parse_vreg(src1)?))
    }))
    .ok_or("footage blend alpha cmpx in BB0 not found")?;

    // Find BT.709 luma block (`0x3e59999a`=R, `0x3f372474`=G, `0x3d93a92a`=B) for exact RGB order.
    let mut luma_rgb = [None; 3];
    for (b, block) in code.p.blocks.iter().enumerate() {
        let mut found = [None; 3];
        for (i, inst) in block.insts.iter().enumerate() {
            let t = &code.text[b][i];
            let chan = if t.contains("0x3e59999a") {
                Some(0)
            } else if t.contains("0x3f372474") {
                Some(1)
            } else if t.contains("0x3d93a92a") {
                Some(2)
            } else {
                None
            };
            if let Some(c) = chan
                && let Some(src_reg) = operands(t).get(2).copied().and_then(parse_vreg)
            {
                found[c] = inst.read(Reg::V(src_reg));
            }
        }
        if found.iter().all(Option::is_some) {
            luma_rgb = found;
            break;
        }
    }
    let luma_rgb = [
        luma_rgb[0].ok_or("footage luma R constant not found")?,
        luma_rgb[1].ok_or("footage luma G constant not found")?,
        luma_rgb[2].ok_or("footage luma B constant not found")?,
    ];

    let gamma22 = if tex_set == 0 {
        let g22_load = unique(code.insts().filter_map(|(b, i, inst, _)| {
            let (_, data) = s_load(inst, "s_buffer_load_dword", 0x1b0)?;
            Some(((b, i), data))
        }))
        .ok_or("footage gamma22 load (0x1b0) not found")?;
        let g22_block = unique(code.p.blocks.iter().enumerate().filter_map(|(b, _)| {
            code.text[b].iter().any(|t| t.contains("0x3ee8ba2e")).then_some(b)
        }))
        .ok_or("footage gamma22 block (0x3ee8ba2e) not found")?;
        let mut exps = Vec::new();
        for (i, inst) in code.p.blocks[g22_block].insts.iter().enumerate() {
            if inst.name() != "v_exp_f32" {
                continue;
            }
            let ops = operands(&code.text[g22_block][i]);
            let [dst_s, src_s] = ops[..] else {
                return Err("unexpected footage gamma22 v_exp_f32");
            };
            let dst_reg = parse_vreg(dst_s).ok_or("gamma22 exp dst not vgpr")?;
            let mul_val = inst
                .read(Reg::V(parse_vreg(src_s).ok_or("gamma22 exp src not vgpr")?))
                .ok_or("gamma22 exp src value missing")?;
            let &(mb, mi) = code.defs.get(&mul_val).ok_or("gamma22 mul def missing")?;
            let mul_inst = &code.p.blocks[mb].insts[mi];
            let mul_ops = operands(&code.text[mb][mi]);
            let log_reg = mul_ops
                .get(2)
                .copied()
                .and_then(parse_vreg)
                .ok_or("gamma22 mul src2 not vgpr")?;
            let log_val = mul_inst
                .read(Reg::V(log_reg))
                .ok_or("gamma22 log value missing")?;
            let &(lb, li) = code.defs.get(&log_val).ok_or("gamma22 log def missing")?;
            let log_inst = &code.p.blocks[lb].insts[li];
            let pre_reg = operands(&code.text[lb][li])
                .get(1)
                .copied()
                .and_then(parse_vreg)
                .ok_or("gamma22 log src not vgpr")?;
            let pre_val = log_inst
                .read(Reg::V(pre_reg))
                .ok_or("gamma22 pre-log value missing")?;
            exps.push(((g22_block, i), dst_reg, pre_val));
        }
        let exps: [(Place, u8, Value); 3] = exps
            .try_into()
            .map_err(|_| "expected 3 v_exp_f32 in footage gamma22 block")?;
        Some((g22_load, exps))
    } else {
        None
    };

    let ictcp_scale = if tex_set == 4 {
        let mut scale_block = None;
        for (b, block) in code.p.blocks.iter().enumerate() {
            let muls: Vec<_> = block
                .insts
                .iter()
                .enumerate()
                .filter(|(_, inst)| inst.name() == "v_mul_legacy_f32")
                .collect();
            if block.insts.len() == 3 && muls.len() == 3 {
                let mut matched = [None; 3];
                for (i, inst) in muls {
                    let ops = operands(&code.text[b][i]);
                    let [dst_s, _s_scale, src_s] = ops[..] else { continue };
                    let (Some(dst_r), Some(src_r)) = (parse_vreg(dst_s), parse_vreg(src_s)) else {
                        continue;
                    };
                    let (Some(post_v), Some(pre_v)) = (inst.write(Reg::V(dst_r)), inst.read(Reg::V(src_r))) else {
                        continue;
                    };
                    for c in 0..3 {
                        if matches_luma(luma_rgb[c], post_v) {
                            matched[c] = Some(((b, i), dst_r, pre_v, post_v));
                        }
                    }
                }
                if matched.iter().all(Option::is_some) {
                    scale_block = Some(matched.map(|m| m.expect("checked")));
                    break;
                }
            }
        }
        let muls = scale_block.ok_or("footage ICtCp scale block not found")?;
        let last_place = muls
            .iter()
            .map(|m| m.0)
            .max_by_key(|p| p.1)
            .expect("3 muls");
        Some((last_place, muls.map(|(_, dst, pre, post)| (dst, pre, post))))
    } else {
        None
    };

    let inv_block = unique(code.insts().filter_map(|(b, _, inst, _)| {
        s_load(inst, "s_buffer_load_dwordx2", 0x138).map(|_| b)
    }))
    .ok_or("footage invert block (0x138) not found")?;

    let bg_rgb = unique(code.p.blocks[inv_block].insts.iter().enumerate().filter_map(|(i, inst)| {
        let Fields::Image { dmask: 0x7, .. } = inst.fields else {
            return None;
        };
        if inst.name() != "image_sample" {
            return None;
        }
        let dst = *operands(&code.text[inv_block][i]).first()?;
        let base = dst
            .strip_prefix("v[")
            .and_then(|s| s.split(':').next())
            .and_then(|n| n.parse::<u8>().ok())?;
        Some([
            inst.write(Reg::V(base))?,
            inst.write(Reg::V(base + 1))?,
            inst.write(Reg::V(base + 2))?,
        ])
    }))
    .ok_or("footage background sample not found")?;

    let mut fg_rgb = [None; 3];
    for (i, inst) in code.p.blocks[inv_block].insts.iter().enumerate() {
        if inst.name() != "v_cndmask_b32" {
            continue;
        }
        let ops = operands(&code.text[inv_block][i]);
        let [dst_s, _inv_s, orig_s, _cond] = ops[..] else { continue };
        let (Some(dst_r), Some(orig_r)) = (parse_vreg(dst_s), parse_vreg(orig_s)) else {
            continue;
        };
        let Some(dst_v) = inst.write(Reg::V(dst_r)) else { continue };
        let Some(orig_v) = inst.read(Reg::V(orig_r)) else { continue };
        // Trace `orig_v` (phi of BB8 luma / BB9 cndmask) to BB9 cndmask src0, then match luma_rgb[c].
        let mut chan = None;
        if let Some(args) = phis.get(&trace_copy(orig_v)) {
            for &a in args {
                if let Some(&(ab, ai)) = code.defs.get(&trace_copy(a)) {
                    let ainst = &code.p.blocks[ab].insts[ai];
                    if ainst.name() == "v_cndmask_b32"
                        && let Some(s0r) = operands(&code.text[ab][ai]).get(1).copied().and_then(parse_vreg)
                        && let Some(s0v) = ainst.read(Reg::V(s0r))
                    {
                        for c in 0..3 {
                            if matches_luma(luma_rgb[c], s0v) || matches_luma(s0v, luma_rgb[c]) {
                                chan = Some(c);
                            }
                        }
                    }
                }
            }
        }
        let c = chan.ok_or("footage invert cndmask channel could not be matched to luma RGB")?;
        if fg_rgb[c].is_some() {
            return Err("duplicate footage fg channel match");
        }
        fg_rgb[c] = Some(dst_v);
    }
    let fg_rgb = [
        fg_rgb[0].ok_or("footage fg R not found")?,
        fg_rgb[1].ok_or("footage fg G not found")?,
        fg_rgb[2].ok_or("footage fg B not found")?,
    ];

    let exp_place = unique(code.insts().filter_map(|(eb, ei, inst, _)| {
        matches!(inst.fields, Fields::Exp { target: 0, .. }).then_some((eb, ei))
    }))
    .ok_or("expected one color export 0 in footage shader")?;

    let (export, entity_mask) = if has_entity_mask {
        let (eb, ei) = exp_place;
        let mut blended = [None; 3];
        let mut first_place = None;
        for i in 0..ei {
            let inst = &code.p.blocks[eb].insts[i];
            if inst.name() != "v_cndmask_b32" {
                continue;
            }
            let ops = operands(&code.text[eb][i]);
            let [_, src0_s, src1_s, _] = ops[..] else { continue };
            let (Some(src0_r), Some(src1_r)) = (parse_vreg(src0_s), parse_vreg(src1_s)) else {
                continue;
            };
            let (Some(src0_v), Some(src1_v)) = (inst.read(Reg::V(src0_r)), inst.read(Reg::V(src1_r))) else {
                continue;
            };
            if let Some(c) = bg_rgb.iter().position(|&b| b == src0_v) {
                if first_place.is_none() {
                    first_place = Some((eb, i));
                }
                blended[c] = Some(src1_v);
            }
        }
        let first_place = first_place.ok_or("footage entity mask cndmasks not found")?;
        let blended = [
            blended[0].ok_or("footage entity mask R not found")?,
            blended[1].ok_or("footage entity mask G not found")?,
            blended[2].ok_or("footage entity mask B not found")?,
        ];
        (None, Some((first_place, blended)))
    } else {
        (Some(exp_place), None)
    };

    Ok(Footage {
        tex_set,
        mode,
        mode_samplers: (mode_samplers, is_hdr_reg),
        white_load,
        gamma22,
        ictcp_scale,
        blend_alpha,
        fg_rgb,
        bg_rgb,
        export,
        entity_mask,
    })
}
