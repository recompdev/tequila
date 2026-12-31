// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! RenoDX HDR lowering hooks for Lower: LUT baker, composite/PostFX, SDR-effects bridge,
//! footage blends, UI blit, UI blur, calibration, screenshot, and finite bloom.

use super::*;

impl<'a> Lower<'a> {
    pub(super) fn hdr_before_inst(&mut self, b: usize, i: usize) -> Result<(), Why> {
        self.hdr_sdr_effects_before(b, i)?;
        self.hdr_footage_before(b, i)
    }

    pub(super) fn hdr_after_inst(&mut self, b: usize, i: usize) -> Result<(), Why> {
        self.hdr_blit(b, i);
        self.hdr_ui_blit(b, i);
        self.hdr_vignette(b, i);
        self.hdr_composite_effects_after(b, i);
        self.hdr_sdr_effects_after(b, i)?;
        self.hdr_footage_after(b, i)?;
        self.hdr_calibration_at(b, i)?;
        self.hdr_screenshot_at(b, i)
    }

    pub(super) fn hdr_export_rgb(
        &mut self,
        e: &Export,
        b: usize,
        i: usize,
        stores: &[(usize, u8, Value, Option<bool>)],
    ) -> Result<Option<[V; 3]>, Why> {
        Ok(if e.target == Target::Color(0)
            && self
                .hdr_sites
                .sdr_effects
                .and_then(|s| s.late_export)
                .is_some_and(|p| p == (b, i))
        {
            let mut vanilla_vals = [None; 3];
            for &(_, col, value, half) in stores {
                if col < 3 && half.is_none() {
                    vanilla_vals[usize::from(col)] = Some(self.float_of(value)?);
                }
            }
            if vanilla_vals.iter().all(Option::is_some) {
                let rgb = vanilla_vals.map(|v| v.expect("checked"));
                let on = self.hdr_sdr_effects_active()?;
                let start = self.cur;
                let custom_block = self.s.m.new_block();
                let vanilla_block = self.s.m.new_block();
                let merge_block = self.s.m.new_block();
                let constants = self.s.layer_constants_handle();
                let args = crate::emit::join::Args {
                    inputs: vec![rgb.to_vec()],
                    texture: None,
                    sampler: None,
                    params_buf: None,
                    lut_buf: None,
                    params_base: None,
                    lut_base: None,
                    constants,
                };
                let (custom_exit, out) = crate::emit::join::emit(
                    &mut self.s,
                    custom_block,
                    crate::emit::join::HDR_SDR_DECODE,
                    &args,
                )
                .map_err(|why| {
                    eprintln!(
                        "HDR-JOIN {:016x}: late composite decode not joined: {why}",
                        crate::emit::by_hash::current_hash()
                    );
                    "HDR late composite decode join failed"
                })?;
                self.s.m.terminate(custom_exit, Term::Br(merge_block));
                self.s.m.terminate(vanilla_block, Term::Br(merge_block));
                self.s
                    .m
                    .terminate(start, Term::CondBr(on, custom_block, vanilla_block));
                let f32t = self.s.t.f32;
                let mut merged = [out[0]; 3];
                for c in 0..3 {
                    let phi = self.s.m.phi(merge_block, f32t);
                    self.s
                        .m
                        .set_phi(phi, vec![(out[c], custom_exit), (rgb[c], vanilla_block)]);
                    merged[c] = phi;
                }
                self.cur = merge_block;
                Some(merged)
            } else {
                None
            }
        } else if e.target == Target::Color(0)
            && let Some(ft) = self.hdr_sites.footage.filter(|f| f.export == Some((b, i)))
        {
            let mut vanilla_vals = [None; 3];
            for &(_, col, value, half) in stores {
                if col < 3 && half.is_none() {
                    vanilla_vals[usize::from(col)] = Some(self.float_of(value)?);
                }
            }
            if vanilla_vals.iter().all(Option::is_some) {
                let on = self
                    .hdr_footage_on
                    .ok_or("HDR footage gate missing at export")?;
                let vanilla_rgb = vanilla_vals.map(|v| v.expect("checked"));
                Some(self.hdr_footage_emit_blend(&ft, vanilla_rgb, on)?)
            } else {
                None
            }
        } else if e.target == Target::Color(0)
            && let Some(blur) = self.hdr_sites.ui_blur.filter(|u| u.export == (b, i))
        {
            let ap1 = [
                self.float_of(blur.ap1[0])?,
                self.float_of(blur.ap1[1])?,
                self.float_of(blur.ap1[2])?,
            ];
            let gamma = self.float_of(blur.gamma)?;
            let mut vanilla_vals = [None; 3];
            for &(_, col, value, half) in stores {
                if col < 3 && half.is_none() {
                    vanilla_vals[usize::from(col)] = Some(self.float_of(value)?);
                }
            }
            if vanilla_vals.iter().all(Option::is_some) {
                let start = self.cur;
                let use_custom = self.hdr_custom_active(start);
                let custom_block = self.s.m.new_block();
                let vanilla_block = self.s.m.new_block();
                let merge_block = self.s.m.new_block();
                let constants = self.s.layer_constants_handle();
                let args = crate::emit::join::Args {
                    inputs: vec![ap1.to_vec(), vec![gamma]],
                    texture: None,
                    sampler: None,
                    params_buf: None,
                    lut_buf: None,
                    params_base: None,
                    lut_base: None,
                    constants,
                };
                let (custom_exit, out) =
                    crate::emit::join::emit(&mut self.s, custom_block, crate::emit::join::HDR_BLUR, &args)
                        .map_err(|why| {
                            eprintln!(
                                "HDR-JOIN {:016x}: UI blur not joined: {why}",
                                crate::emit::by_hash::current_hash()
                            );
                            "HDR UI blur join failed"
                        })?;
                self.s.m.terminate(custom_exit, Term::Br(merge_block));
                self.s.m.terminate(vanilla_block, Term::Br(merge_block));
                self.s
                    .m
                    .terminate(start, Term::CondBr(use_custom, custom_block, vanilla_block));
                let f32t = self.s.t.f32;
                let mut merged = [out[0]; 3];
                for c in 0..3 {
                    let phi = self.s.m.phi(merge_block, f32t);
                    self.s.m.set_phi(
                        phi,
                        vec![
                            (out[c], custom_exit),
                            (vanilla_vals[c].expect("checked"), vanilla_block),
                        ],
                    );
                    merged[c] = phi;
                }
                self.cur = merge_block;
                Some(merged)
            } else {
                None
            }
        } else {
            None
        })
    }

    /// The composite's HDR flag as its own instruction (block, place) loads it, made where the
    /// join needs it: a dword, not 0 where the title outputs HDR.
    fn hdr_flag(&mut self, (fb, fi): (usize, usize)) -> Result<V, Why> {
        let x = self.x;
        let flag_inst = &x.p.blocks[fb].insts[fi];
        let before = self.capture.replace(Vec::new());
        let loaded = self.smem_lowered(flag_inst, (fb, fi));
        let taken = std::mem::replace(&mut self.capture, before).unwrap_or_default();
        loaded?;
        match taken[..] {
            [flag] => Ok(flag),
            _ => Err("the HDR join: the composite's HDR flag is not one dword"),
        }
    }

    fn hdr_cbv_float(&mut self, row: u32, col: u32) -> V {
        let c = self.cur;
        let h = self.s.layer_constants_handle();
        let ret = self.s.t.cbuf_ret;
        let r = self.s.m.i32(row);
        let vec = self.s.op(c, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[h, r]);
        let bits = self.s.m.extract(c, vec, col);
        self.as_float(bits)
    }

    fn hdr_effects_active(&mut self) -> V {
        let on = self.hdr_custom_active(self.cur);
        if let Some(flag) = self.hdr_sites.hdr_flag
            && let Ok(guest_hdr) = self.hdr_flag(flag)
        {
            let zero = self.s.m.i32(0);
            let hdr = self.s.m.cmp(self.cur, pred::NE, guest_hdr, zero);
            self.s.m.bin(self.cur, Bin::And, on, hdr)
        } else {
            on
        }
    }

    fn hdr_lerp_from_one(&mut self, target: V, strength: V, on: V) -> V {
        let c = self.cur;
        let one = self.s.m.f32(1.0f32.to_bits());
        let delta = self.s.m.bin(c, Bin::Sub, target, one);
        let scaled = self.s.m.bin(c, Bin::Mul, delta, strength);
        let lerped = self.s.m.bin(c, Bin::Add, one, scaled);
        self.s.m.select(c, on, lerped, target)
    }

    fn hdr_vignette(&mut self, b: usize, i: usize) {
        let reg = self
            .hdr_sites
            .masks
            .iter()
            .flatten()
            .find_map(|&(sb, si, reg)| ((sb, si) == (b, i)).then_some(reg))
            .or_else(|| {
                self.hdr_sites
                    .composite_effects
                    .and_then(|e| e.bloom_vignette)
                    .filter(|&(p, _)| p == (b, i))
                    .map(|(_, reg)| reg)
            });
        let Some(reg) = reg else { return };
        let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::V(reg)) else { return };
        let Ok(strength) = self.float_of(new) else { return };
        let guest_hdr = self.hdr_sites.hdr_flag.and_then(|flag| self.hdr_flag(flag).ok());
        let c = self.cur;
        let h = self.s.layer_constants_handle();
        let row = self.s.m.i32(3);
        let ret = self.s.t.cbuf_ret;
        let r = self.s.op(c, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[h, row]);
        let setting = self.s.m.extract(c, r, 2);
        let setting = self.as_float(setting);
        let f32t = self.s.t.f32;
        let setting = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 7, &[setting]);
        let flags = self.s.m.extract(c, r, 3);
        let flags = self.as_float(flags);
        let half = self.s.m.f32(0.5f32.to_bits());
        let on = self.s.m.cmp(c, pred::OGT, flags, half);
        let zero = self.s.m.i32(0);
        let on = if let Some(flag) = guest_hdr {
            let hdr = self.s.m.cmp(c, pred::NE, flag, zero);
            self.s.m.bin(c, Bin::And, on, hdr)
        } else if self.hdr_sites.sdr_effects.is_some() || self.hdr_sites.composite_effects.is_some() {
            on
        } else {
            self.s.m.bool(false)
        };
        let row = self.s.m.i32(6);
        let r = self.s.op(c, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[h, row]);
        let override_field = self.s.m.extract(c, r, 1);
        let override_field = self.as_float(override_field);
        let force = self.s.m.cmp(c, pred::OGT, override_field, half);
        let on = self.s.m.bin(c, Bin::Or, force, on);
        let active = self.hdr_custom_active(c);
        let on = self.s.m.bin(c, Bin::And, active, on);
        let scaled = self.s.m.bin(c, Bin::Mul, strength, setting);
        let passed = self.s.m.select(c, on, scaled, strength);
        let dword = self.as_int(passed);
        self.vals.insert(new, Val::I32(dword));
        self.floats.insert(new, passed);
    }

    fn hdr_composite_effects_after(&mut self, b: usize, i: usize) {
        let Some(fx) = self.hdr_sites.composite_effects else {
            return;
        };
        // Dynamic gradient: replace `scene * gv * gh` with `scene * lerp(1, gv * gh, strength)`.
        if let Some((_, dst_reg, scene_v, gv_v, gh_v)) = fx
            .dynamic_gradient
            .muls
            .into_iter()
            .find(|&(p, _, _, _, _)| p == (b, i))
            && let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::V(dst_reg))
            && let (Ok(vanilla), Ok(scene), Ok(gv), Ok(gh)) = (
                self.float_of(new),
                self.float_of(scene_v),
                self.float_of(gv_v),
                self.float_of(gh_v),
            )
        {
            let on = self.hdr_effects_active();
            let strength = self.hdr_cbv_float(7, 2);
            let one = self.s.m.f32(1.0f32.to_bits());
            let changed = self.s.m.cmp(self.cur, pred::ONE, strength, one);
            let active = self.s.m.bin(self.cur, Bin::And, on, changed);
            let combined = self.s.m.bin(self.cur, Bin::Mul, gv, gh);
            let factor = self.hdr_lerp_from_one(combined, strength, active);
            let mod_val = self.s.m.bin(self.cur, Bin::Mul, scene, factor);
            let passed = self.s.m.select(self.cur, active, mod_val, vanilla);
            let dword = self.as_int(passed);
            self.vals.insert(new, Val::I32(dword));
            self.floats.insert(new, passed);
        }
        // Bloom weight: scale clamped `bloom_weight` by `larp_bloom` (row 7 .x).
        if fx.bloom_weight.0 == (b, i)
            && let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::V(fx.bloom_weight.1))
            && let Ok(vanilla) = self.float_of(new)
        {
            let on = self.hdr_effects_active();
            let strength = self.hdr_cbv_float(7, 0);
            let scaled = self.s.m.bin(self.cur, Bin::Mul, vanilla, strength);
            let passed = self.s.m.select(self.cur, on, scaled, vanilla);
            let dword = self.as_int(passed);
            self.vals.insert(new, Val::I32(dword));
            self.floats.insert(new, passed);
        }
        // Scotopic weight: scale clamped `scotopic_weight` by `larp_scotopic_shift` (row 6 .w).
        if let Some((place, dst_reg)) = fx.scotopic_weight
            && place == (b, i)
            && let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::V(dst_reg))
            && let Ok(vanilla) = self.float_of(new)
        {
            let on = self.hdr_effects_active();
            let strength = self.hdr_cbv_float(6, 3);
            let scaled = self.s.m.bin(self.cur, Bin::Mul, vanilla, strength);
            let passed = self.s.m.select(self.cur, on, scaled, vanilla);
            let dword = self.as_int(passed);
            self.vals.insert(new, Val::I32(dword));
            self.floats.insert(new, passed);
        }
        // Lens flare intensity: scale `lens_flare_params.x` by `larp_lens_flares` (row 7 .y).
        if let Some((place, reg)) = fx.lens_flare
            && place == (b, i)
            && let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::S(reg))
            && let Ok(vanilla) = self.float_of(new)
        {
            let on = self.hdr_effects_active();
            let strength = self.hdr_cbv_float(7, 1);
            let scaled = self.s.m.bin(self.cur, Bin::Mul, vanilla, strength);
            let passed = self.s.m.select(self.cur, on, scaled, vanilla);
            let dword = self.as_int(passed);
            self.vals.insert(new, Val::I32(dword));
            self.floats.insert(new, passed);
        }
        // Local exposure contrast: `lerp(1, vanilla, strength)` for shadow (7.w), highlight (8.x), detail (8.y).
        if let Some(le) = fx.local_exposure
            && le.load == (b, i)
        {
            let on = self.hdr_effects_active();
            for (reg, (row, col)) in le.regs.into_iter().zip([(7, 3), (8, 0), (8, 1)]) {
                if let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::S(reg))
                    && let Ok(vanilla) = self.float_of(new)
                {
                    let strength = self.hdr_cbv_float(row, col);
                    let passed = self.hdr_lerp_from_one(vanilla, strength, on);
                    let dword = self.as_int(passed);
                    self.vals.insert(new, Val::I32(dword));
                    self.floats.insert(new, passed);
                }
            }
        }
    }

    pub(super) fn hdr_custom_active(&mut self, block: usize) -> V {
        let constants = self.s.layer_constants_handle();
        let ret = self.s.t.cbuf_ret;
        let half = self.s.m.f32(0.5f32.to_bits());
        let row0 = self.s.m.i32(0);
        let r0 = self.s.op(block, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[constants, row0]);
        let tm_bits = self.s.m.extract(block, r0, 0);
        let tm = self.s.m.cast(block, Cast::Bitcast, tm_bits, self.s.t.f32);
        let row3 = self.s.m.i32(3);
        let r3 = self.s.op(block, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[constants, row3]);
        let flags_bits = self.s.m.extract(block, r3, 3);
        let flags = self.s.m.cast(block, Cast::Bitcast, flags_bits, self.s.t.f32);
        let is_custom = self.s.m.cmp(block, pred::OGT, tm, half);
        let is_active = self.s.m.cmp(block, pred::OGT, flags, half);
        self.s.m.bin(block, Bin::And, is_active, is_custom)
    }

    fn hdr_sdr_effects_active(&mut self) -> Result<V, Why> {
        let block = self.cur;
        let constants = self.s.layer_constants_handle();
        let ret = self.s.t.cbuf_ret;
        let half = self.s.m.f32(0.5f32.to_bits());
        let five_half = self.s.m.f32(5.5f32.to_bits());
        let row0 = self.s.m.i32(0);
        let r0 = self.s.op(block, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[constants, row0]);
        let tm_bits = self.s.m.extract(block, r0, 0);
        let tm = self.s.m.cast(block, Cast::Bitcast, tm_bits, self.s.t.f32);
        let row3 = self.s.m.i32(3);
        let r3 = self.s.op(block, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[constants, row3]);
        let flags_bits = self.s.m.extract(block, r3, 3);
        let flags = self.s.m.cast(block, Cast::Bitcast, flags_bits, self.s.t.f32);
        let gt_zero = self.s.m.cmp(block, pred::OGT, tm, half);
        let lt_hdrshot = self.s.m.cmp(block, pred::OLT, tm, five_half);
        let is_active = self.s.m.cmp(block, pred::OGT, flags, half);
        let on = self.s.m.bin(block, Bin::And, is_active, gt_zero);
        let mut on = self.s.m.bin(block, Bin::And, on, lt_hdrshot);
        if let Some(flag) = self.hdr_sites.hdr_flag {
            let guest_hdr = self.hdr_flag(flag)?;
            let zero = self.s.m.i32(0);
            let is_hdr = self.s.m.cmp(self.cur, pred::NE, guest_hdr, zero);
            on = self.s.m.bin(self.cur, Bin::And, on, is_hdr);
        }
        if let Some(use_luts) = self.hdr_sites.sdr_effects.and_then(|s| s.use_luts) {
            let ul = self.i32_of(use_luts)?;
            let zero = self.s.m.i32(0);
            let is_lut = self.s.m.cmp(self.cur, pred::NE, ul, zero);
            on = self.s.m.bin(self.cur, Bin::And, on, is_lut);
        }
        Ok(on)
    }

    fn hdr_apply_rgb_join(&mut self, text: &str, rgb_vals: [Value; 3], on: V) -> Result<(), Why> {
        let rgb = [
            self.float_of(rgb_vals[0])?,
            self.float_of(rgb_vals[1])?,
            self.float_of(rgb_vals[2])?,
        ];
        let start = self.cur;
        let join_block = self.s.m.new_block();
        let pass_block = self.s.m.new_block();
        let merge_block = self.s.m.new_block();
        let constants = self.s.layer_constants_handle();
        let args = crate::emit::join::Args {
            inputs: vec![rgb.to_vec()],
            texture: None,
            sampler: None,
            params_buf: None,
            lut_buf: None,
            params_base: None,
            lut_base: None,
            constants,
        };
        let (join_exit, out) = crate::emit::join::emit(&mut self.s, join_block, text, &args)
            .map_err(|why| {
                eprintln!(
                    "HDR-JOIN {:016x}: SDR-effects join failed: {why}",
                    crate::emit::by_hash::current_hash()
                );
                "HDR SDR-effects join failed"
            })?;
        self.s.m.terminate(join_exit, Term::Br(merge_block));
        self.s.m.terminate(pass_block, Term::Br(merge_block));
        self.s.m.terminate(start, Term::CondBr(on, join_block, pass_block));
        let f32t = self.s.t.f32;
        self.cur = merge_block;
        for c in 0..3 {
            let phi = self.s.m.phi(merge_block, f32t);
            self.s
                .m
                .set_phi(phi, vec![(out[c], join_exit), (rgb[c], pass_block)]);
            let dword = self.as_int(phi);
            self.vals.insert(rgb_vals[c], Val::I32(dword));
            self.floats.insert(rgb_vals[c], phi);
        }
        Ok(())
    }

    fn hdr_sdr_effects_before(&mut self, b: usize, i: usize) -> Result<(), Why> {
        let Some((place, rgb_vals)) = self
            .hdr_sites
            .sdr_effects
            .and_then(|s| s.composite_decode)
            .filter(|&(p, _)| p == (b, i))
        else {
            return Ok(());
        };
        let _ = place;
        let on = self.hdr_sdr_effects_active()?;
        self.hdr_apply_rgb_join(crate::emit::join::HDR_SDR_DECODE, rgb_vals, on)
    }

    fn hdr_sdr_effects_after(&mut self, b: usize, i: usize) -> Result<(), Why> {
        let Some(fx) = self.hdr_sites.sdr_effects else {
            return Ok(());
        };
        if let Some((place, rgb_vals)) = fx.late_encode
            && place == (b, i)
        {
            let on = self.hdr_sdr_effects_active()?;
            self.hdr_apply_rgb_join(crate::emit::join::HDR_SDR_ENCODE, rgb_vals, on)?;
        }
        if fx.vig_white.0 == (b, i) {
            let reg = fx.vig_white.1;
            if let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::S(reg)) {
                let vanilla = self.float_of(new)?;
                let on = self.hdr_sdr_effects_active()?;
                let zero = self.s.m.f32(0.0f32.to_bits());
                let passed = self.s.m.select(self.cur, on, zero, vanilla);
                let dword = self.as_int(passed);
                self.vals.insert(new, Val::I32(dword));
                self.floats.insert(new, passed);
            }
        }
        let Some(fg) = fx.film_grain else {
            return Ok(());
        };
        if fg.blend_load == (b, i) {
            let inst = &self.x.p.blocks[b].insts[i];
            if let (Some(strength_v), Some(compress_v)) = (
                inst.write(Reg::S(fg.strength_reg)),
                inst.write(Reg::S(fg.compress_reg)),
            ) {
                let vanilla_strength = self.float_of(strength_v)?;
                let vanilla_compress = self.i32_of(compress_v)?;
                let soft_light = self.i32_of(fg.soft_light)?;
                let overlay = self.i32_of(fg.overlay)?;
                let on = self.hdr_sdr_effects_active()?;
                let c = self.cur;
                let zero_i = self.s.m.i32(0);
                let has_hdr = self.s.m.cmp(c, pred::NE, vanilla_compress, zero_i);
                let unscale = self.s.m.bin(c, Bin::And, on, has_hdr);
                let is_soft = self.s.m.cmp(c, pred::NE, soft_light, zero_i);
                let is_over = self.s.m.cmp(c, pred::NE, overlay, zero_i);
                let is_blend = self.s.m.bin(c, Bin::Or, is_soft, is_over);
                let two = self.s.m.f32(2.0f32.to_bits());
                let twenty = self.s.m.f32(20.0f32.to_bits());
                let inv_scale = self.s.m.select(c, is_blend, two, twenty);
                let scaled = self.s.m.bin(c, Bin::Mul, vanilla_strength, inv_scale);
                let new_strength = self.s.m.select(c, unscale, scaled, vanilla_strength);
                let strength_dw = self.as_int(new_strength);
                self.vals.insert(strength_v, Val::I32(strength_dw));
                self.floats.insert(strength_v, new_strength);
                let new_compress = self.s.m.select(c, on, zero_i, vanilla_compress);
                self.vals.insert(compress_v, Val::I32(new_compress));
                self.floats.remove(&compress_v);
            }
        }
        if let Some((_, dst_reg, color_val)) =
            fg.sqrts.into_iter().find(|&(place, _, _)| place == (b, i))
            && let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::V(dst_reg))
        {
            let vanilla_sqrt = self.float_of(new)?;
            let color = self.float_of(color_val)?;
            let on = self.hdr_sdr_effects_active()?;
            let c = self.cur;
            let f32t = self.s.t.f32;
            let zero = self.s.m.f32(0.0f32.to_bits());
            let abs_c = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 6, &[color]);
            let root = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 24, &[abs_c]);
            let neg_root = self.s.m.bin(c, Bin::Sub, zero, root);
            let is_neg = self.s.m.cmp(c, pred::OLT, color, zero);
            let sign_root = self.s.m.select(c, is_neg, neg_root, root);
            let passed = self.s.m.select(c, on, sign_root, vanilla_sqrt);
            let dword = self.as_int(passed);
            self.vals.insert(new, Val::I32(dword));
            self.floats.insert(new, passed);
        }
        if let Some((_, dst_reg, one_minus_2g_val, color_val, two_g_val)) =
            fg.darks.into_iter().find(|&(place, _, _, _, _)| place == (b, i))
            && let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::V(dst_reg))
        {
            let vanilla_dark = self.float_of(new)?;
            let one_minus_2g = self.float_of(one_minus_2g_val)?;
            let color = self.float_of(color_val)?;
            let two_g = self.float_of(two_g_val)?;
            let on = self.hdr_sdr_effects_active()?;
            let c = self.cur;
            let f32t = self.s.t.f32;
            let abs_c = self.s.op(c, "unary.f32", Attr::ReadNone, f32t, 6, &[color]);
            let prod = self.s.m.bin(c, Bin::Mul, one_minus_2g, abs_c);
            let safe_dark = self.s.m.bin(c, Bin::Add, prod, two_g);
            let passed = self.s.m.select(c, on, safe_dark, vanilla_dark);
            let dword = self.as_int(passed);
            self.vals.insert(new, Val::I32(dword));
            self.floats.insert(new, passed);
        }
        Ok(())
    }

    fn hdr_footage_emit_blend(
        &mut self,
        ft: &crate::emit::hdr_join::Footage,
        vanilla_rgb: [V; 3],
        on: V,
    ) -> Result<[V; 3], Why> {
        let fg = [
            self.float_of(ft.fg_rgb[0])?,
            self.float_of(ft.fg_rgb[1])?,
            self.float_of(ft.fg_rgb[2])?,
        ];
        let bg = [
            self.float_of(ft.bg_rgb[0])?,
            self.float_of(ft.bg_rgb[1])?,
            self.float_of(ft.bg_rgb[2])?,
        ];
        let alpha = self.float_of(ft.blend_alpha)?;
        let mode = self.s.m.i32(u32::from(ft.mode));
        let start = self.cur;
        let custom_block = self.s.m.new_block();
        let vanilla_block = self.s.m.new_block();
        let merge_block = self.s.m.new_block();
        let constants = self.s.layer_constants_handle();
        let args = crate::emit::join::Args {
            inputs: vec![fg.to_vec(), bg.to_vec(), vec![alpha], vec![mode]],
            texture: None,
            sampler: None,
            params_buf: None,
            lut_buf: None,
            params_base: None,
            lut_base: None,
            constants,
        };
        let (custom_exit, out) =
            crate::emit::join::emit(&mut self.s, custom_block, crate::emit::join::HDR_FOOTAGE, &args)
                .map_err(|why| {
                    eprintln!(
                        "HDR-JOIN {:016x}: footage blend not joined: {why}",
                        crate::emit::by_hash::current_hash()
                    );
                    "HDR footage blend join failed"
                })?;
        self.s.m.terminate(custom_exit, Term::Br(merge_block));
        self.s.m.terminate(vanilla_block, Term::Br(merge_block));
        self.s
            .m
            .terminate(start, Term::CondBr(on, custom_block, vanilla_block));
        let f32t = self.s.t.f32;
        let mut merged = [out[0]; 3];
        for c in 0..3 {
            let phi = self.s.m.phi(merge_block, f32t);
            self.s
                .m
                .set_phi(phi, vec![(out[c], custom_exit), (vanilla_rgb[c], vanilla_block)]);
            merged[c] = phi;
        }
        self.cur = merge_block;
        Ok(merged)
    }

    fn hdr_footage_before(&mut self, b: usize, i: usize) -> Result<(), Why> {
        let Some(ft) = self.hdr_sites.footage else {
            return Ok(());
        };
        let Some((place, blended_vals)) = ft.entity_mask.filter(|&(p, _)| p == (b, i)) else {
            return Ok(());
        };
        let _ = place;
        let on = self.hdr_footage_on.ok_or("HDR footage gate missing before entity mask")?;
        let vanilla_rgb = [
            self.float_of(blended_vals[0])?,
            self.float_of(blended_vals[1])?,
            self.float_of(blended_vals[2])?,
        ];
        let merged = self.hdr_footage_emit_blend(&ft, vanilla_rgb, on)?;
        for c in 0..3 {
            let dw = self.as_int(merged[c]);
            self.vals.insert(blended_vals[c], Val::I32(dw));
            self.floats.insert(blended_vals[c], merged[c]);
        }
        Ok(())
    }

    fn hdr_footage_after(&mut self, b: usize, i: usize) -> Result<(), Why> {
        let Some(ft) = self.hdr_sites.footage else {
            return Ok(());
        };
        if ft.mode_samplers.0 == (b, i) {
            let is_hdr_val = self.x.p.blocks[b].insts[i]
                .write(Reg::S(ft.mode_samplers.1))
                .ok_or("HDR footage is_hdr write missing")?;
            let orig_is_hdr = self.i32_of(is_hdr_val)?;
            let white_bits = self.hdr_flag(ft.white_load)?;
            let white_f = self.as_float(white_bits);
            let on = self.hdr_sdr_effects_active()?;
            let c = self.cur;
            let zero_i = self.s.m.i32(0);
            let one_f = self.s.m.f32(1.0f32.to_bits());
            let is_hdr_nz = self.s.m.cmp(c, pred::NE, orig_is_hdr, zero_i);
            let white_gt1 = self.s.m.cmp(c, pred::OGT, white_f, one_f);
            let use_sdr = self.s.m.bin(c, Bin::And, on, is_hdr_nz);
            let use_sdr = self.s.m.bin(c, Bin::And, use_sdr, white_gt1);
            self.hdr_footage_on = Some(use_sdr);
            if ft.tex_set != 4 {
                let eff_is_hdr = self.s.m.select(c, use_sdr, zero_i, orig_is_hdr);
                self.vals.insert(is_hdr_val, Val::I32(eff_is_hdr));
                self.floats.remove(&is_hdr_val);
            }
        }
        if let Some(((g22_place, g22_reg), exps)) = ft.gamma22 {
            if g22_place == (b, i) {
                let on = self.hdr_footage_on.ok_or("HDR footage gate missing at gamma22")?;
                let g22_val = self.x.p.blocks[b].insts[i]
                    .write(Reg::S(g22_reg))
                    .ok_or("HDR footage gamma22 write missing")?;
                let orig_g22 = self.i32_of(g22_val)?;
                let one_i = self.s.m.i32(1);
                let eff_g22 = self.s.m.select(self.cur, on, one_i, orig_g22);
                self.vals.insert(g22_val, Val::I32(eff_g22));
                self.floats.remove(&g22_val);
            }
            if let Some((_, dst_reg, pre_log_src)) =
                exps.into_iter().find(|&(place, _, _)| place == (b, i))
            {
                let on = self.hdr_footage_on.ok_or("HDR footage gate missing at gamma22 exp")?;
                let dst_val = self.x.p.blocks[b].insts[i]
                    .write(Reg::V(dst_reg))
                    .ok_or("HDR footage gamma22 exp write missing")?;
                let exp_f = self.float_of(dst_val)?;
                let src_f = self.float_of(pre_log_src)?;
                let c = self.cur;
                let zero_f = self.s.m.f32(0.0f32.to_bits());
                let le_zero = self.s.m.cmp(c, pred::OLE, src_f, zero_f);
                let zero_it = self.s.m.bin(c, Bin::And, on, le_zero);
                let safe_exp = self.s.m.select(c, zero_it, zero_f, exp_f);
                let dw = self.as_int(safe_exp);
                self.vals.insert(dst_val, Val::I32(dw));
                self.floats.insert(dst_val, safe_exp);
            }
        }
        if let Some((last_place, muls)) = ft.ictcp_scale
            && last_place == (b, i)
        {
            let on = self.hdr_footage_on.ok_or("HDR footage gate missing at ICtCp scale")?;
            let pre_rgb = [
                self.float_of(muls[0].1)?,
                self.float_of(muls[1].1)?,
                self.float_of(muls[2].1)?,
            ];
            let post_rgb = [
                self.float_of(muls[0].2)?,
                self.float_of(muls[1].2)?,
                self.float_of(muls[2].2)?,
            ];
            let start = self.cur;
            let custom_block = self.s.m.new_block();
            let vanilla_block = self.s.m.new_block();
            let merge_block = self.s.m.new_block();
            let constants = self.s.layer_constants_handle();
            let args = crate::emit::join::Args {
                inputs: vec![pre_rgb.to_vec()],
                texture: None,
                sampler: None,
                params_buf: None,
                lut_buf: None,
                params_base: None,
                lut_base: None,
                constants,
            };
            let (custom_exit, out) = crate::emit::join::emit(
                &mut self.s,
                custom_block,
                crate::emit::join::HDR_FOOTAGE_ICTCP,
                &args,
            )
            .map_err(|why| {
                eprintln!(
                    "HDR-JOIN {:016x}: footage ICtCp not joined: {why}",
                    crate::emit::by_hash::current_hash()
                );
                "HDR footage ICtCp join failed"
            })?;
            self.s.m.terminate(custom_exit, Term::Br(merge_block));
            self.s.m.terminate(vanilla_block, Term::Br(merge_block));
            self.s
                .m
                .terminate(start, Term::CondBr(on, custom_block, vanilla_block));
            let f32t = self.s.t.f32;
            self.cur = merge_block;
            for c in 0..3 {
                let phi = self.s.m.phi(merge_block, f32t);
                self.s.m.set_phi(
                    phi,
                    vec![(out[c], custom_exit), (post_rgb[c], vanilla_block)],
                );
                let dw = self.as_int(phi);
                self.vals.insert(muls[c].2, Val::I32(dw));
                self.floats.insert(muls[c].2, phi);
            }
        }
        Ok(())
    }

    fn emit_hdr_color0_export(&mut self, block: usize, rgba: [V; 4]) -> Result<(), Why> {
        let id = self.color_outputs[0].ok_or("missing color output 0")?;
        let comp = {
            let el = &mut self.s.outputs[id];
            el.usage |= 0xF;
            el.comp
        };
        let void = self.s.t.void;
        if comp != 9 {
            return Err("HDR output must target a float color attachment");
        }
        for (col, val) in rgba.into_iter().enumerate() {
            let id_v = self.s.m.i32(id as u32);
            let row_v = self.s.m.i32(0);
            let col_v = self.s.m.i8(col as u8);
            self.s.op(
                block,
                "storeOutput.f32",
                Attr::NoUnwind,
                void,
                5,
                &[id_v, row_v, col_v, val],
            );
        }
        self.s.m.terminate(block, Term::Ret);
        Ok(())
    }

    fn hdr_blit(&mut self, b: usize, i: usize) {
        let Some(site) = self.hdr_sites.blit else { return };
        let hash = crate::emit::by_hash::current_hash();
        let x = self.x;
        let Ok(mode) = self.i32_of(site.mode) else {
            if site.shoulder == (b, i) {
                eprintln!("HDR-JOIN {hash:016x}: not joined: the transfer mode has no value");
            }
            return;
        };
        if site.shoulder == (b, i) {
            let Some(new) = x.p.blocks[b].insts[i].write(Reg::V(site.reg)) else { return };
            let Ok(factor) = self.i32_of(new) else {
                eprintln!("HDR-JOIN {hash:016x}: not joined: the shoulder's factor has no value");
                return;
            };
            let c = self.cur;
            let on_custom = self.hdr_custom_active(c);
            let one = self.s.m.i32(1);
            let hdr = self.s.m.cmp(c, 34, mode, one);
            let on = self.s.m.bin(c, Bin::And, on_custom, hdr);
            let unit = self.s.m.i32(1.0f32.to_bits());
            let passed = self.s.m.select(c, on, unit, factor);
            self.vals.insert(new, Val::I32(passed));
            self.floats.remove(&new);
            eprintln!("HDR-JOIN {hash:016x}: the shoulder passed over at {:#x}", x.p.blocks[b].insts[i].machine.offset);
            return;
        }
        let Some((_, reg, raw_val)) = site
            .brightness
            .into_iter()
            .flatten()
            .find(|&(place, _, _)| place == (b, i))
        else {
            return;
        };
        let Some(new) = x.p.blocks[b].insts[i].write(Reg::V(reg)) else { return };
        let (Ok(vanilla), Ok(raw)) = (self.float_of(new), self.float_of(raw_val)) else {
            return;
        };
        let c = self.cur;
        let on_custom = self.hdr_custom_active(c);
        let one = self.s.m.i32(1);
        let hdr = self.s.m.cmp(c, 34, mode, one);
        let on = self.s.m.bin(c, Bin::And, on_custom, hdr);
        let zero = self.s.m.f32(0.0f32.to_bits());
        let clamped = self.max_min(true, zero, raw);
        let passed = self.s.m.select(c, on, clamped, vanilla);
        let dword = self.as_int(passed);
        self.vals.insert(new, Val::I32(dword));
        self.floats.insert(new, passed);
    }

    fn hdr_ui_blit(&mut self, b: usize, i: usize) {
        let Some(site) = self.hdr_sites.ui_blit.filter(|s| s.scale == (b, i)) else { return };
        let Some(new) = self.x.p.blocks[b].insts[i].write(Reg::V(site.reg)) else { return };
        let Ok(vanilla_scale) = self.float_of(new) else { return };
        let c = self.cur;
        let on = self.hdr_custom_active(c);
        let constants = self.s.layer_constants_handle();
        let row3 = self.s.m.i32(3);
        let ret = self.s.t.cbuf_ret;
        let r3 = self.s.op(c, "cbufferLoadLegacy.i32", Attr::ReadOnly, ret, 59, &[constants, row3]);
        let ui_bits = self.s.m.extract(c, r3, 1);
        let ui_nits = self.s.m.cast(c, Cast::Bitcast, ui_bits, self.s.t.f32);
        let passed = self.s.m.select(c, on, ui_nits, vanilla_scale);
        let dword = self.as_int(passed);
        self.vals.insert(new, Val::I32(dword));
        self.floats.insert(new, passed);
    }

    fn hdr_calibration_at(&mut self, b: usize, i: usize) -> Result<(), Why> {
        let Some(cal) = self.hdr_sites.calibration.filter(|c| c.sample == (b, i)) else {
            return Ok(());
        };
        let hash = crate::emit::by_hash::current_hash();
        let params_src = self
            .descriptors
            .get(&(cal.params_site, false))
            .copied()
            .ok_or("HDR calibration params buffer untracked")?;
        let scene = [
            self.float_of(cal.scene[0])?,
            self.float_of(cal.scene[1])?,
            self.float_of(cal.scene[2])?,
        ];
        let entry_cur = self.cur;
        let use_custom = self.hdr_custom_active(entry_cur);
        let custom_block = self.s.m.new_block();
        let vanilla_cont = self.s.m.new_block();
        self.cur = custom_block;
        let (params_h, params_base) = self.hdr_static_byte_buf(params_src)?;
        let constants = self.s.layer_constants_handle();
        let args = crate::emit::join::Args {
            inputs: vec![scene.to_vec()],
            texture: None,
            sampler: None,
            params_buf: Some(params_h),
            lut_buf: None,
            params_base: Some(params_base),
            lut_base: None,
            constants,
        };
        let (exit, out) =
            crate::emit::join::emit(&mut self.s, custom_block, crate::emit::join::HDR_CALIBRATION, &args)
                .map_err(|why| {
                    eprintln!("HDR-JOIN {hash:016x}: calibration not joined: {why}");
                    "HDR calibration join failed"
                })?;
        let one_f = self.s.m.f32(1.0f32.to_bits());
        self.emit_hdr_color0_export(exit, [out[0], out[1], out[2], one_f])?;
        self.s.m.terminate(entry_cur, Term::CondBr(use_custom, custom_block, vanilla_cont));
        self.cur = vanilla_cont;
        eprintln!("HDR-JOIN {hash:016x}: calibration joined");
        Ok(())
    }

    fn hdr_screenshot_at(&mut self, b: usize, i: usize) -> Result<(), Why> {
        let Some(shot) = self.hdr_sites.screenshot.filter(|s| s.sample == (b, i)) else {
            return Ok(());
        };
        let hash = crate::emit::by_hash::current_hash();
        let frame = [
            self.float_of(shot.frame[0])?,
            self.float_of(shot.frame[1])?,
            self.float_of(shot.frame[2])?,
        ];
        let entry_cur = self.cur;
        let use_custom = self.hdr_custom_active(entry_cur);
        let custom_block = self.s.m.new_block();
        let vanilla_cont = self.s.m.new_block();
        self.cur = custom_block;
        let constants = self.s.layer_constants_handle();
        let args = crate::emit::join::Args {
            inputs: vec![frame.to_vec()],
            texture: None,
            sampler: None,
            params_buf: None,
            lut_buf: None,
            params_base: None,
            lut_base: None,
            constants,
        };
        let (exit, out) =
            crate::emit::join::emit(&mut self.s, custom_block, crate::emit::join::HDR_SCREENSHOT, &args)
                .map_err(|why| {
                    eprintln!("HDR-JOIN {hash:016x}: screenshot not joined: {why}");
                    "HDR screenshot join failed"
                })?;
        let one_f = self.s.m.f32(1.0f32.to_bits());
        self.emit_hdr_color0_export(exit, [out[0], out[1], out[2], one_f])?;
        self.s.m.terminate(entry_cur, Term::CondBr(use_custom, custom_block, vanilla_cont));
        self.cur = vanilla_cont;
        eprintln!("HDR-JOIN {hash:016x}: screenshot joined");
        Ok(())
    }

    /// [`crate::emit::hdr_join`]: emits our function after the LUT's sample (its result `lut`, as
    /// dwords) and gives the dwords the composite goes on with.
    pub(super) fn hdr_join(&mut self, at: &crate::emit::hdr_join::Site, texture: V, sampler: Option<V>, lut: &[V]) -> Result<Vec<V>, Why> {
        let joined = self.try_hdr_join(at, texture, sampler, lut);
        Ok(crate::emit::join::or_lut(joined, lut, crate::emit::by_hash::current_hash()))
    }

    fn try_hdr_join(&mut self, at: &crate::emit::hdr_join::Site, texture: V, sampler: Option<V>, lut: &[V]) -> Result<Vec<V>, String> {
        let sampler = sampler.ok_or("the HDR join: the LUT is sampled with a sampler a branch chooses")?;
        if lut.len() != 3 {
            return Err("the grading LUT does not have three channels".into());
        }
        let floats = |me: &mut Self, vs: &[Value]| vs.iter().map(|&v| me.float_of(v)).collect::<Result<Vec<V>, Why>>();
        let lut_f: Vec<V> = lut.iter().map(|&x| self.as_float(x)).collect();
        let ungraded = floats(self, &at.ungraded)?;
        let grade_log = floats(self, &at.grade_log)?;
        let scale = floats(self, &[at.lut_scale, at.lut_offset])?;
        let flag = self.hdr_flag(at.hdr_flag.ok_or("missing HDR flag")?)?;
        // The pixel's position (the marker of the calibration shots' two frames, tone map
        // types 10 and 11): the program's own SV_Position.
        let position = match self.s.inputs.iter().position(|e| e.kind == 3) {
            Some(id) => {
                let mut xy = Vec::new();
                for col in 0..2 {
                    xy.push(match self.load_any_input(id, col) {
                        Val::I32(v) | Val::Bit(v) => {
                            if self.s.m.type_of(v) == self.s.t.f32 { v } else { self.as_float(v) }
                        }
                        Val::Missing(why) => return Err(why.into()),
                    });
                }
                xy
            }
            None => return Err("missing SV_Position".into()),
        };
        let constants = self.s.layer_constants_handle();
        let args = crate::emit::join::Args {
            inputs: vec![position, lut_f, ungraded, grade_log, scale, vec![flag]],
            texture: Some(texture),
            sampler: Some(sampler),
            params_buf: None,
            lut_buf: None,
            params_base: None,
            lut_base: None,
            constants,
        };
        let (exit, out) = crate::emit::join::emit(&mut self.s, self.cur, crate::emit::join::HDR, &args)?;
        self.cur = exit;
        Ok(out[..3].iter().map(|&x| self.as_int(x)).collect())
    }

    /// Preserve the finite bloom policy before any blend, including the SDR path.
    pub(super) fn finite_bloom(&mut self, dword: V) -> V {
        let c = self.cur;
        let x = self.as_float(dword);
        let finite = self.s.op(c, "isSpecialFloat.f32", Attr::ReadNone, self.s.t.i1, 10, &[x]);
        let zero = self.s.m.f32(0);
        let hi = self.s.m.f32(65504.0f32.to_bits());
        let nonnegative = self.s.op(c, "binary.f32", Attr::ReadNone, self.s.t.f32, 35, &[x, zero]);
        let bounded = self.s.op(c, "binary.f32", Attr::ReadNone, self.s.t.f32, 36, &[nonnegative, hi]);
        let result = self.s.m.select(c, finite, bounded, zero);
        self.as_int(result)
    }
}
