//! Ported from larp-more-better v0.6.3 (gfx_canon.rs, GPL-3.0-or-later).
//!
//! Mesh or vertex with optional pixel stage. The two stages have separate
//! constant blocks, view tables and static samplers. Only the system shift
//! and stride buffers use shared bindings. The PSO retains the host's root
//! flags, shader bytecode, formats, sample mask and fixed-function state.

use super::{
    cs_canon::{Counters, Layout, Refusal},
    host::Stage,
};
use larp_shader::{
    HwStage,
    emit::{HostShader, PROMOTED_SRV_BASE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, sites},
};
use std::sync::OnceLock;
use windows::Win32::Graphics::Direct3D12::*;

pub(crate) const GFX_UNIFIED_ROOT_ENV: &str = "LARP_GFX_UNIFIED_ROOT";

/// On by default. A changed layout gets a new PSO blob name. Replacements
/// and unsupported layouts continue to use the host's ordinary signature.
pub(crate) fn unified_root() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = unified_root_from(std::env::var(GFX_UNIFIED_ROOT_ENV).ok().as_deref());
        if on {
            tracing::info!("canonical graphics root signatures: on ({GFX_UNIFIED_ROOT_ENV})");
        }
        on
    })
}

fn unified_root_from(raw: Option<&str>) -> bool {
    crate::perf_flags::flag_on_default_on(raw)
}

static COUNTERS: Counters = Counters::new();

/// Logs how many graphics pipelines took a canonical root.
pub(crate) fn report() {
    if unified_root() {
        COUNTERS.report("graphics pipelines");
    }
}

/// The pipeline refused a canonical root at its creation: it is made again
/// with its own (counted as a failure).
pub(crate) fn pipeline_refused() {
    COUNTERS.failed();
}

fn try_map(up: &HostShader, ps: Option<&HostShader>, stores: bool) -> Result<Layout, Refusal> {
    let (vis, limit, views): (_, _, &[u8]) = match up.stage {
        HwStage::Ms => (D3D12_SHADER_VISIBILITY_MESH, 4, &[2, 3]),
        HwStage::Vs => (D3D12_SHADER_VISIBILITY_VERTEX, 8, &[0, 2, 3]),
        _ => return Err(Refusal::Stages),
    };
    if ps.is_some_and(|p| p.stage != HwStage::Ps) {
        return Err(Refusal::Stages);
    }
    let pixel = D3D12_SHADER_VISIBILITY_PIXEL;
    let mut root = Layout::default();
    // Tequila's translator commonly emits 17-20 words plus promoted
    // views. The fixed LMB prefix would exceed 64 DWORDs on many of these.
    // Canonicalize by the actual register set instead. Register order is
    // independent of discovery order, and there are no padding descriptors.
    let dense = |t: &HostShader, max| {
        t.user_data.iter().any(|u| u.index >= max)
            || !t.promoted_srvs.is_empty() || !t.promoted_table_srvs.is_empty()
            || !t.promoted_samplers.is_empty() || t.promoted_bundle != 0
    };
    if dense(up, limit) || !up.root_cbvs.is_empty() || ps.is_some_and(|t| dense(t, 8) || t.root_cbvs.len() > 2) {
        let mut system = Vec::new();
        for slot in [SLOT_SHIFTS, SLOT_STRIDES] {
            if up.root_srvs.contains(&slot) || ps.is_some_and(|p| p.root_srvs.contains(&slot)) {
                system.push((slot, root.srv(D3D12_SHADER_VISIBILITY_ALL, slot, stores)));
            }
        }
        for (t, visibility, allowed) in [(up, vis, views)].into_iter().chain(ps.map(|p| (p, pixel, &[][..]))) {
            if t.user_data.iter().any(|u| u.index >= 32) {
                return Err(Refusal::UserData);
            }
            let words = t.user_data_dwords();
            let constants = if words == 0 { (0, 0) } else { root.constants(visibility, words) };
            let mut srvs = system.clone();
            let mut regs = t.root_srvs.clone();
            regs.sort_unstable();
            for reg in regs {
                let param = match reg {
                    SLOT_SHIFTS | SLOT_STRIDES => continue,
                    SLOT_TABLES => root.tables(visibility),
                    _ if allowed.contains(&reg)
                        || ((PROMOTED_SRV_BASE..sites::SLOT_RTAS).contains(&reg)
                            && t.promoted_srvs.iter().any(|v| v.0 == reg)) => root.srv(visibility, reg, stores),
                    _ => return Err(Refusal::RootSrv),
                };
                srvs.push((reg, param));
            }
            root.map_stage(t, visibility, constants, 8, &srvs, &[], Some(stores))?;
        }
        return Ok(root);
    }
    let up_data = root.constants(vis, limit);
    let ps_data = ps.map(|_| root.constants(pixel, 8));
    let mut up_srvs = vec![(SLOT_TABLES, root.tables(vis))];
    let mut ps_srvs = Vec::new();
    if ps.is_some() {
        ps_srvs.push((SLOT_TABLES, root.tables(pixel)));
    }
    for slot in [SLOT_SHIFTS, SLOT_STRIDES] {
        let param = root.srv(D3D12_SHADER_VISIBILITY_ALL, slot, stores);
        up_srvs.push((slot, param));
        ps_srvs.push((slot, param));
    }
    for &slot in views {
        up_srvs.push((slot, root.srv(vis, slot, stores)));
    }
    root.map_stage(up, vis, up_data, 0, &up_srvs, &[], None)?;
    if let Some((ps, data)) = ps.zip(ps_data) {
        root.map_stage(ps, pixel, data, 2, &ps_srvs, &[], None)?;
    }
    Ok(root)
}

/// Supply host::root_signature with the original flags and device. On None
/// continue with the original signature and unmodified stage bindings.
pub(crate) fn try_create<T>(
    bound: &mut [Stage],
    create: impl FnOnce(&[D3D12_ROOT_PARAMETER1], &[D3D12_STATIC_SAMPLER_DESC]) -> Option<T>,
) -> Option<T> {
    if !unified_root() || bound.iter().any(|s| s.translated().replaced) {
        return None;
    }
    let (up, ps) = match &*bound {
        [up] => (up, None),
        [up, ps] => (up, Some(&ps.translated().host)),
        _ => return None,
    };
    let stores = up.translated().stores || bound.get(1).is_some_and(|s| s.translated().stores);
    let root = match try_map(&up.translated().host, ps, stores) {
        Ok(root) => root,
        Err(reason) => {
            COUNTERS.refused(reason);
            return None;
        }
    };
    let made = root.create(bound, create);
    if made.is_some() { COUNTERS.taken() } else { COUNTERS.failed() }
    made
}

#[cfg(test)]
mod tests {
    use super::super::cs_canon::shader;
    use super::*;
    use larp_shader::emit::StaticSampler;

    fn promoted_mesh() -> HostShader {
        let mut ms = shader(HwStage::Ms, 19);
        ms.root_srvs = vec![129, SLOT_TABLES, 3, 128];
        ms.promoted_srvs = vec![(128, 4, 10, 32), (129, 4, 7, 64)];
        ms.root_cbvs = vec![129, 128];
        ms.promoted_cbvs = vec![(128, 2, 5), (129, 2, 10)];
        ms.promoted_table_srvs = vec![(0, 1, 2, 11), (1, 1, 3, 2), (2, 1, 4, 10)];
        ms.promoted_bundle = 2;
        ms.promoted_samplers = vec![(0, 5, 9, 2)];
        ms
    }

    #[test]
    fn promoted_mesh_unifies_register_permutations_and_respects_the_budget() {
        let mut ms = promoted_mesh();
        let mut ps = shader(HwStage::Ps, 20);
        ps.root_cbvs = (128..132).collect();
        ps.promoted_cbvs = (128..132).map(|reg| (reg, 1, reg.into())).collect();
        // 20 + 7 SRV DWORDs + 4 CBV DWORDs + 3 tables, then 20 + 8.
        let layout = try_map(&ms, Some(&ps), false).unwrap();
        assert_eq!(layout.cost(), 62);
        layout.check_bindings(&[&ms, &ps]);
        ms.root_srvs.reverse();
        ms.root_cbvs.reverse();
        let again = try_map(&ms, Some(&ps), false).unwrap();
        again.check_bindings(&[&ms, &ps]);
        assert_eq!(layout.serialize(), again.serialize());
        assert_ne!(layout.serialize(), try_map(&ms, Some(&ps), true).unwrap().serialize());
        ps.root_srvs.push(SLOT_SHIFTS);
        assert_eq!(try_map(&ms, Some(&ps), true).unwrap().cost(), 64);
        ps.root_srvs.push(SLOT_TABLES);
        assert_eq!(try_map(&ms, Some(&ps), true).err(), Some(Refusal::Budget));
        ms.promoted_table_srvs[1].0 = 0;
        assert_eq!(try_map(&ms, None, false).err(), Some(Refusal::Promotions));
    }

    #[test]
    fn host_binding_plan_changes_indices_only_after_successful_creation() {
        use super::super::{host::BundlePlan, native_half};
        let ms = promoted_mesh();
        let mut bound = [Stage {
            shader: super::super::shader("mesh", b"canonical mesh binding plan fixture"),
            plan: native_half(ms.clone(), vec![]).plan(),
            user_data: Some((20, 20)),
            root_cbvs: vec![],
            root_srvs: vec![(SLOT_TABLES, 21), (3, 22)],
            root_uavs: vec![],
            promoted_srvs: vec![(1, 4, 7, 64, 23), (0, 4, 10, 32, 24)],
            promoted_cbvs: vec![(2, 10, 25), (2, 5, 26)],
            promoted_table_srvs: vec![(15, 1, 2, 11, 27)],
            promoted_bundle: Some(BundlePlan {
                param: 28, count: 2, entries: vec![(0, 255, 1, 3, 2), (1, 255, 1, 4, 10)],
            }),
            promoted_samplers: vec![(5, 9, 2, 29)],
            promoted_table_uavs: vec![],
            promoted_uav_bundle: None,
            walks_listed: false,
            rays_miss: false,
            heap_structures: false,
            quad: false,
            fallback: false,
            lean: false,
        }];
        let layout = || try_map(&ms, None, false).unwrap();
        assert_eq!(layout().create(&mut bound, |_, _| None::<()>), None);
        assert_eq!(bound[0].user_data, Some((20, 20)));
        assert_eq!(bound[0].promoted_bundle.as_ref().unwrap().param, 28);
        bound[0].promoted_srvs[0].3 = 0;
        assert_eq!(layout().create(&mut bound, |_, _| -> Option<()> { panic!("mismatched plan") }), None);
        bound[0].promoted_srvs[0].3 = 64;
        assert_eq!(layout().create(&mut bound, |params, _| Some(params.len())), Some(10));
        let s = &bound[0];
        assert_eq!(s.user_data, Some((0, 20)));
        assert_eq!(s.root_srvs, [(SLOT_TABLES, 4), (3, 1)]);
        assert_eq!(s.promoted_srvs, [(1, 4, 7, 64, 3), (0, 4, 10, 32, 2)]);
        assert_eq!(s.promoted_cbvs, [(2, 10, 6), (2, 5, 5)]);
        assert_eq!(s.promoted_table_srvs, [(15, 1, 2, 11, 7)]);
        assert_eq!(s.promoted_bundle.as_ref().unwrap().param, 8);
        assert_eq!(s.promoted_samplers, [(5, 9, 2, 9)]);
    }

    /// Run separately with a captured pipeline directory. The cache location
    /// is process-wide. Translate the original containers, without applying
    /// replacements (those always keep their original root).
    #[test]
    #[ignore = "requires LARP_ROOT_AUDIT_DIR with created-shaders.bin and created-pipelines.bin"]
    fn audit_captured_roots() {
        use super::super::{blobs, created, cs_canon::check_compute};
        use std::collections::{HashMap, HashSet};
        use std::sync::Mutex;

        blobs::use_pipeline_cache(std::env::var_os("LARP_ROOT_AUDIT_DIR").unwrap().into());
        let containers = created::containers();
        let pipelines = created::list();
        assert!(!containers.is_empty() && !pipelines.is_empty());
        let count = containers.len();
        let todo = Mutex::new(containers.into_iter());
        let translated = Mutex::new(HashMap::new());
        std::thread::scope(|s| {
            for _ in 0..16 {
                s.spawn(|| loop {
                    let Some((key, created::StoredShader::Bytes(_, bytes))) = todo.lock().unwrap().next() else { break };
                    if let Ok(mut host) = larp_shader::emit::translate(&bytes) {
                        host.dxil = Vec::new();
                        translated.lock().unwrap().insert(key, host);
                    }
                });
            }
        });
        let translated = translated.into_inner().unwrap();
        let mut accepted = [0usize; 3];
        let mut roots = HashSet::new();
        let mut inspect = |layout: Layout, kind: usize| {
            accepted[kind] += 1;
            roots.insert(layout.serialize());
        };
        for t in translated.values() {
            let dummy = shader(HwStage::Vs, 0);
            let (up, ps) = match t.stage {
                HwStage::Cs => {
                    if let Some(root) = check_compute(t) {
                        inspect(root, 0);
                    }
                    continue;
                }
                HwStage::Ps => (&dummy, Some(t)),
                _ => (t, None),
            };
            if let Ok(root) = try_map(up, ps, false) {
                root.check_bindings(&[up, ps.unwrap_or(up)][..1 + usize::from(ps.is_some())]);
                inspect(root, 1);
            }
        }
        let mut missing = 0;
        for p in &pipelines {
            let Some(stages) = p.shaders.iter().map(|(_, key)| translated.get(key)).collect::<Option<Vec<_>>>() else {
                missing += 1;
                continue;
            };
            match stages.as_slice() {
                [cs] if cs.stage == HwStage::Cs => {
                    if let Some(root) = check_compute(cs) {
                        inspect(root, 2);
                    }
                }
                [up] | [up, _] => {
                    for stores in [false, true] {
                        if let Ok(root) = try_map(up, stages.get(1).copied(), stores) {
                            root.check_bindings(&stages);
                            inspect(root, 2);
                        }
                    }
                }
                _ => {}
            }
        }
        eprintln!("Translated {}/{count} containers, {} pipeline records ({missing} missing translations), accepted CS / graphics / pipeline variants {accepted:?}, {} signatures", translated.len(), pipelines.len(), roots.len());
        assert!(accepted.iter().all(|&n| n != 0));
    }

    #[test]
    #[ignore = "requires a hardware D3D12 adapter"]
    fn device_accepts_graphics_and_compute_root_variants() {
        use super::super::cs_canon::check_compute;

        let host = crate::host::host().unwrap();
        let create = |root: Layout| {
            let bytes = root.serialize();
            // SAFETY: the signature was serialized from a live layout.
            let _: ID3D12RootSignature = unsafe { host.device.CreateRootSignature(0, &bytes) }.unwrap();
        };
        for stores in [false, true] {
            create(try_map(&promoted_mesh(), Some(&shader(HwStage::Ps, 20)), stores).unwrap());
        }
        for stage in [HwStage::Vs, HwStage::Ms] {
            let up = shader(stage, 4);
            for stores in [false, true] {
                create(try_map(&up, None, stores).unwrap());
                for mask in 0..4 {
                    let mut ps = shader(HwStage::Ps, 8);
                    for i in (0..2).filter(|i| mask & (1 << i) != 0) {
                        ps.root_cbvs.push(128 + i);
                        ps.promoted_cbvs.push((128 + i, i, 0));
                    }
                    create(try_map(&up, Some(&ps), stores).unwrap());
                }
            }
        }
        for (words, cap) in [(20, 8), (28, 6)] {
            let mut cs = shader(HwStage::Cs, words);
            for i in 0..cap {
                cs.root_cbvs.push(128 + i);
                cs.promoted_cbvs.push((128 + i, i, 0));
            }
            create(check_compute(&cs).unwrap());
        }
    }

    #[test]
    fn mesh_and_vertex_share_system_srvs_only() {
        for (stage, limit, cost, base) in [(HwStage::Ms, 4, 24, 8), (HwStage::Vs, 8, 30, 9)] {
            let mut up = shader(stage, limit);
            let mut ps = shader(HwStage::Ps, 5);
            up.root_srvs = vec![SLOT_TABLES, SLOT_SHIFTS, 2];
            ps.root_srvs = vec![SLOT_SHIFTS, SLOT_TABLES];
            ps.root_cbvs = vec![129];
            ps.promoted_cbvs = vec![(129, 3, 55)];
            let mapped = try_map(&up, Some(&ps), false).unwrap();
            assert_eq!(mapped.cost(), cost);
            assert_eq!(mapped.stages[0].user_data, Some((0, limit)));
            assert_eq!(mapped.stages[1].user_data, Some((1, 8)));
            assert_eq!(
                mapped.stages[0].root_srvs,
                [(SLOT_TABLES, 2), (SLOT_SHIFTS, 4), (2, base - 2)]
            );
            assert_eq!(
                mapped.stages[1].root_srvs,
                [(SLOT_SHIFTS, 4), (SLOT_TABLES, 3)]
            );
            assert_eq!(mapped.stages[1].promoted_cbvs, [(3, 55, base)]);
            let blob = mapped.serialize();
            let mut light_ps = shader(HwStage::Ps, 0);
            light_ps.root_cbvs = vec![129];
            light_ps.promoted_cbvs = vec![(129, 0, 1)];
            let light = try_map(&shader(stage, 0), Some(&light_ps), false).unwrap();
            assert_eq!(blob, light.serialize());
            assert_ne!(blob, try_map(&up, Some(&ps), true).unwrap().serialize());
            assert!(!try_map(&up, None, false).unwrap().serialize().is_empty());
        }
    }

    #[test]
    fn sparse_pixel_cbvs_and_every_constant_extent_bind_whole_blocks() {
        for (stage, limit) in [(HwStage::Ms, 4), (HwStage::Vs, 8)] {
            for words in 0..=limit {
                let mut up = shader(stage, words);
                up.root_srvs = vec![2, 3, SLOT_STRIDES, SLOT_SHIFTS, SLOT_TABLES];
                if stage == HwStage::Vs {
                    up.root_srvs.push(0);
                }
                try_map(&up, None, false).unwrap().check_bindings(&[&up]);
                for n in 0..=8 {
                    for mask in 0..4 {
                        let mut ps = shader(HwStage::Ps, n);
                        ps.root_srvs = vec![SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES];
                        for i in (0..2).rev().filter(|i| mask & (1 << i) != 0) {
                            ps.root_cbvs.push(128 + i);
                            ps.promoted_cbvs.push((128 + i, i, n));
                        }
                        for stores in [false, true] {
                            let root = try_map(&up, Some(&ps), stores).unwrap();
                            root.check_bindings(&[&up, &ps]);
                            assert_eq!(root.stages[0].user_data, Some((0, limit)));
                            assert_eq!(root.stages[1].user_data, Some((1, 8)));
                            assert!(!root.serialize().is_empty());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn stage_local_samplers_cannot_alias() {
        let mut vs = shader(HwStage::Vs, 4);
        let mut ps = shader(HwStage::Ps, 4);
        let a = StaticSampler::from_words([0; 4]);
        let b = StaticSampler { filter: 0x15, ..a };
        vs.static_samplers.push(a);
        ps.static_samplers.push(b);
        let blob = try_map(&vs, Some(&ps), false).unwrap().serialize();
        std::mem::swap(&mut vs.static_samplers, &mut ps.static_samplers);
        assert_ne!(blob, try_map(&vs, Some(&ps), false).unwrap().serialize());
        vs.stage = HwStage::Ms;
        assert_ne!(blob, try_map(&vs, Some(&ps), false).unwrap().serialize());
    }

    #[test]
    fn unsupported_stage_pairs_and_views_keep_the_original_layout() {
        let mut ms = shader(HwStage::Ms, 4);
        let mut ps = shader(HwStage::Ps, 8);
        assert_eq!(try_map(&ps, None, false).err(), Some(Refusal::Stages));
        assert_eq!(try_map(&ms, Some(&ms), false).err(), Some(Refusal::Stages));
        assert_eq!(
            try_map(&shader(HwStage::Vs, 33), None, false).err(),
            Some(Refusal::UserData)
        );
        ps.user_data[0].index = 32;
        assert_eq!(
            try_map(&ms, Some(&ps), false).err(),
            Some(Refusal::UserData)
        );
        ps.user_data.clear();
        ps.root_srvs = vec![2];
        assert_eq!(try_map(&ms, Some(&ps), false).err(), Some(Refusal::RootSrv));
        ms.root_srvs = vec![0];
        assert_eq!(try_map(&ms, None, false).err(), Some(Refusal::RootSrv));
        ms.stage = HwStage::Vs;
        assert!(try_map(&ms, None, false).is_ok());
        ms.root_uavs.push(0);
        assert_eq!(try_map(&ms, None, false).err(), Some(Refusal::RootUav));
        ms.root_uavs.clear();
        ms.promoted_samplers.push((1, 1, 0, 0));
        assert_eq!(try_map(&ms, None, false).err(), Some(Refusal::Promotions));
    }

    #[test]
    fn unified_root_defaults_on_with_explicit_opt_outs() {
        assert!(unified_root_from(None));
        assert!(unified_root_from(Some("")));
        assert_eq!(unified_root(), unified_root_from(std::env::var(GFX_UNIFIED_ROOT_ENV).ok().as_deref()));
        for s in ["0", "OFF", " false ", "No"] {
            assert!(!unified_root_from(Some(s)));
        }
        for s in ["1", " on ", "TRUE", "yes"] {
            assert!(unified_root_from(Some(s)));
        }
    }
}
