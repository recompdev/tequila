//! Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, GPL-3.0-or-later.
//! Run the original tone-map builder only when the live b13 switch is active.
//! The game retains its original dispatch on the other side of the branch.
use super::*;

impl Lower<'_> {
    // Resolve fixed table descriptors before the first guest instruction.
    fn hdr_static_table_entry(&mut self, src: &Source) -> Result<V, Why> {
        let (table_slot, dword) = self.table_place(src).ok_or("HDR join descriptor not a static table entry")?;
        let base = self.host_word(RootType::Table, table_slot, 0);
        let disp = self.s.m.i32(dword * 4);
        let addr = self.s.m.bin(self.cur, Bin::Add, base, disp);
        Ok(self.heap_slot(RootType::Table, addr, false))
    }

    pub(super) fn hdr_static_byte_buf(&mut self, src: &Source) -> Result<(V, V), Why> {
        // Preserve the short address for raw reads of constant records.
        // note_slot would turn these into CBV descriptor indices, which
        // cannot be used as ByteAddressBuffer SRVs by the LUT/calibration.
        // The output UAV still goes through listed() below.
        let entry = self.hdr_static_table_entry(src)?;
        let (_, slot, _) = self.in_heap(entry);
        // A materialized raw view may begin 4, 8 or 12 bytes early.
        // Decode packed shifts or t253 exactly as the guest buffer loads do.
        let (at, _) = self.listed_shift_bounded(src, entry, true);
        let h = self.s.heap_handle(self.cur, slot, false, false, (11, 0));
        Ok((h, at))
    }

    pub(super) fn hdr_lut_baker_prologue(&mut self, baker: crate::emit::hdr_join::LutBaker) -> Result<(), Why> {
        let hash = crate::emit::by_hash::current_hash();
        let threads = self.s.threads.ok_or("HDR LUT baker missing thread-group size")?;
        let params_src = self
            .descriptors
            .get(&(baker.params_site, false))
            .copied()
            .ok_or("HDR LUT baker params buffer untracked")?;
        let lut_src = self
            .descriptors
            .get(&(baker.lut_site, false))
            .copied()
            .ok_or("HDR LUT baker coding buffer untracked")?;
        let store_src = self
            .descriptors
            .get(&(baker.store_site, false))
            .copied()
            .ok_or("HDR LUT baker output UAV untracked")?;

        let entry = self.s.entry;
        let mut tid = [self.s.m.i32(0); 3];
        for c in 0..3u8 {
            let gid = match self.compute_id("groupId.i32", 94, c) {
                Val::I32(v) => v,
                _ => return Err("groupId"),
            };
            let lid = match self.thread_id(c) {
                Val::I32(v) => v,
                _ => return Err("threadId"),
            };
            let dim = self.s.m.i32(threads[usize::from(c)]);
            let base = self.s.m.bin(entry, Bin::Mul, gid, dim);
            tid[usize::from(c)] = self.s.m.bin(entry, Bin::Add, base, lid);
        }

        let constants = self.s.layer_constants_handle();
        let use_custom = self.hdr_custom_active(entry);

        let custom_block = self.s.m.new_block();
        let join_block = self.s.m.new_block();
        let vanilla_entry = self.s.m.new_block();

        // Emit custom_block and join_block before terminating `entry` so static view handles
        // and user-data reads can still emit their declarations into `entry`. Resolve static
        // `RootType::Table` entries directly instead of `self.handle`, because block 0 has
        // not populated `self.vals` yet.
        self.cur = custom_block;
        let (lut_h, lut_base) = self.hdr_static_byte_buf(lut_src)?;
        let undef = self.s.m.undef(self.s.t.i32);
        let mask = self.s.m.i8(15);
        let align = self.s.m.i32(4);
        let i32t = self.s.t.i32;
        let res_ret = self.s.m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
        let lut_raw = self.s.op(
            custom_block,
            "rawBufferLoad.i32",
            Attr::ReadOnly,
            res_ret,
            139,
            &[lut_h, lut_base, undef, mask, align],
        );
        let scale_i = self.s.m.extract(custom_block, lut_raw, 0);
        let scale_f = self.s.m.cast(custom_block, Cast::Bitcast, scale_i, self.s.t.f32);
        let zero_f = self.s.m.f32(0.0f32.to_bits());
        let max_f = self.s.m.f32(1.0e9f32.to_bits());
        let gt_zero = self.s.m.cmp(custom_block, pred::OGT, scale_f, zero_f);
        let lt_max = self.s.m.cmp(custom_block, pred::OLT, scale_f, max_f);
        let lut_valid = self.s.m.bin(custom_block, Bin::And, gt_zero, lt_max);
        self.s.m.terminate(custom_block, Term::CondBr(lut_valid, join_block, vanilla_entry));

        self.cur = join_block;
        let (params_h, params_base) = self.hdr_static_byte_buf(params_src)?;
        let store_props = (4 | 0x1000, 0x409);
        let store_entry = self.hdr_static_table_entry(store_src)?;
        let slot = self.listed(store_src, store_entry, false, store_props);
        let uav_h = self.s.heap_handle(self.cur, slot, false, false, store_props);
        let args = crate::emit::join::Args {
            inputs: vec![
                vec![tid[0], tid[1], tid[2]],
                vec![self.s.m.i32(u32::from(baker.gamut_compress))],
            ],
            texture: None,
            sampler: None,
            params_buf: Some(params_h),
            lut_buf: Some(lut_h),
            params_base: Some(params_base),
            lut_base: Some(lut_base),
            constants,
        };
        let (exit, out) = crate::emit::join::emit(&mut self.s, join_block, crate::emit::join::HDR_LUT, &args)
            .map_err(|why| {
                eprintln!("HDR-JOIN {hash:016x}: LUT baker not joined: {why}");
                "HDR LUT baker join failed"
            })?;
        let one_f = self.s.m.f32(1.0f32.to_bits());
        let mask_f = self.s.m.i8(0xF);
        let void = self.s.t.void;
        self.s.op(
            exit,
            "textureStore.f32",
            Attr::NoUnwind,
            void,
            67,
            &[uav_h, tid[0], tid[1], tid[2], out[0], out[1], out[2], one_f, mask_f],
        );
        self.s.m.terminate(exit, Term::Ret);
        self.s.m.terminate(entry, Term::CondBr(use_custom, custom_block, vanilla_entry));
        self.cur = vanilla_entry;
        eprintln!(
            "HDR-JOIN {hash:016x}: LUT baker joined (gamut_compress={})",
            baker.gamut_compress
        );
        Ok(())
    }

}
