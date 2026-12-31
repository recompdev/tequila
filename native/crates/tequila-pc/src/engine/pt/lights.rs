//! Phase 19 reads the source descriptors before the title applies its 2,048
//! light ring and per-cell limits. Both original collectors still run.
//! Adapted from larp-more-better v0.9.0, GPL-3.0-or-later

use super::{LightRecord, frontdoor::slot, read, runtime, sites::*};
use std::sync::{
    Mutex, MutexGuard,
    atomic::{AtomicU64, Ordering::Relaxed},
};

pub(super) const MAX_PC_LIGHTS: usize = 40_000;
const SPOT: u32 = 2;
const SOURCE_DESC_STRIDE: usize = 32;
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Room for the next frame's lights, which the backend hands back with every frame's. A
/// collector has it to itself while it fills it.
static SCRATCH: Mutex<Vec<LightRecord>> = Mutex::new(Vec::new());

fn scratch() -> MutexGuard<'static, Vec<LightRecord>> {
    SCRATCH.lock().unwrap_or_else(|e| e.into_inner())
}

/// Nothing stays of it once path tracing is off. (`LARP_PC_PT_CPU_OPT=0`: up to 3.7 MiB do.)
pub(super) fn reset() {
    if crate::render::pt::cpu_opt_enabled() {
        *scratch() = Vec::new();
    }
}

// 16-byte aligned stack output written by `0x4e50940` (matching `[rsp+0x140]` in `0x4f90330`).
#[repr(C, align(16))]
pub(super) struct ExpandedLight(pub(super) [u8; 0x100]);

impl ExpandedLight {
    fn zeroed() -> Self {
        Self([0u8; 0x100])
    }

    fn read_f32(&self, off: usize) -> f32 {
        f32::from_le_bytes(self.0[off..off + 4].try_into().unwrap())
    }

    fn read_f32x3(&self, off: usize) -> [f32; 3] {
        [
            self.read_f32(off),
            self.read_f32(off + 4),
            self.read_f32(off + 8),
        ]
    }

    fn read_u32(&self, off: usize) -> u32 {
        u32::from_le_bytes(self.0[off..off + 4].try_into().unwrap())
    }
}

// Packs a verified expanded light (`0x4e50940` output) and clip plane (`0x4e506f0` output)
// into our wide 96-byte PC light record.
// Verified offsets from `0x4e50c70` and `0x4f90de0`:
// - `+0x00`: world position (`[f32; 3]`)
// - `+0x10`: linear RGB color (`[f32; 3]`)
// - `+0x20`: spot direction (`[f32; 3]`)
// - `+0x30`: projection basis (`[f32; 3]`)
// - `+0x40`: radius (`f32`), `+0x44`: intensity (`f32`)
// - `+0x50`: cosInner (`f32`), `+0x54`: cosOuter (`f32`)
// - `+0x84`: light type (`u32`, `2` = spot)
pub(super) fn passes_angular_cull(
    kind: u32,
    radius: f32,
    capsule_len: f32,
    pos_rel: [f32; 3],
    p9_ang_deg: f32,
) -> bool {
    if p9_ang_deg <= 0.0 || p9_ang_deg.is_nan() {
        return true;
    }
    let r = if kind == 4 {
        radius + capsule_len * 0.5
    } else {
        radius
    };
    let dist_sq = pos_rel[0] * pos_rel[0] + pos_rel[1] * pos_rel[1] + pos_rel[2] * pos_rel[2];
    let mut ang = r.atan2(dist_sq.sqrt());
    if r < 0.0 {
        ang += std::f32::consts::TAU;
    }
    57.295776f32 * ang > p9_ang_deg
}

pub(super) fn stable_light_id(owner0: usize, owner1: usize, index: u32) -> u32 {
    let mix = |value: u64| {
        let value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    };
    let id = mix(mix(mix(owner0 as u64) ^ owner1 as u64) ^ u64::from(index));
    ((id >> 32) as u32).max(1)
}

pub(super) fn pack(
    exp: &ExpandedLight,
    radius: f32,
    clip_plane: [f32; 4],
    origin: [f32; 3],
    flags: u8,
    stable_id: u32,
) -> Option<LightRecord> {
    let kind = exp.read_u32(0x84);
    if kind != SPOT {
        return None;
    }
    let pos_world = exp.read_f32x3(0x00);
    let linear_rgb = exp.read_f32x3(0x10);
    let dir = exp.read_f32x3(0x20);
    let basis = exp.read_f32x3(0x30);
    let intensity = exp.read_f32(0x44);
    let cos_inner = exp.read_f32(0x50);
    let cos_outer = exp.read_f32(0x54);

    if radius <= 1e-4 || intensity <= 0.0 || !radius.is_finite() || !intensity.is_finite() {
        return None;
    }
    let pos_rel = [
        pos_world[0] - origin[0],
        pos_world[1] - origin[1],
        pos_world[2] - origin[2],
    ];
    if !pos_rel.iter().all(|v| v.is_finite())
        || !linear_rgb.iter().all(|v| v.is_finite() && *v >= 0.0)
        || !dir.iter().all(|v| v.is_finite())
        || !basis.iter().all(|v| v.is_finite())
        || !cos_inner.is_finite()
        || !cos_outer.is_finite()
        || !clip_plane.iter().all(|v| v.is_finite())
    {
        return None;
    }
    let inv_width = 1.0f32 / (cos_inner - cos_outer).max(1e-6);
    Some(LightRecord {
        pos_radius: [pos_rel[0], pos_rel[1], pos_rel[2], radius],
        dir_cos_outer: [dir[0], dir[1], dir[2], cos_outer],
        basis_inv_width: [basis[0], basis[1], basis[2], inv_width],
        rgb_intensity: [linear_rgb[0], linear_rgb[1], linear_rgb[2], intensity],
        clip_plane,
        meta: [SPOT, u32::from(flags), stable_id, 255],
    })
}

pub(super) struct Helpers {
    pub expand:
        unsafe extern "system" fn(usize, usize, u32, u8, *mut ExpandedLight, f32, u8) -> f32,
    pub radius: unsafe extern "system" fn(*const ExpandedLight) -> f32,
    pub clip_index: unsafe extern "system" fn(u32) -> u32,
    pub clip_pack: unsafe extern "system" fn(*mut [f32; 4], *const [f32; 4], f32, f32),
}

/// Evaluates the exact clip plane for descriptor `(owner0, owner2, idx)` matching
/// `0x4f908cb..0x4f9092a` (`0x4e50630` + `0x4e506f0`).
unsafe fn read_clip_plane(helpers: &Helpers, owner0: usize, owner2: usize, idx: usize) -> [f32; 4] {
    if owner0 == 0 || owner2 == 0 {
        return [0.0; 4];
    }
    unsafe {
        if read::<u16>(owner0 + 0x88) == 0 {
            return [0.0; 4];
        }
        let clip_indices = read::<usize>(owner0 + 0x80);
        if clip_indices == 0 {
            return [0.0; 4];
        }
        let clip_word = read::<u32>(clip_indices + 4 * idx);
        if clip_word == 0 {
            return [0.0; 4];
        }
        let plane_idx = (helpers.clip_index)(clip_word) as usize;
        let planes = read::<usize>(owner2);
        let scales = read::<usize>(owner2 + 0x10);
        if planes == 0 || scales == 0 {
            return [0.0; 4];
        }
        #[repr(C, align(16))]
        struct AlignedF4([f32; 4]);
        let raw_plane = AlignedF4(read::<[f32; 4]>(planes + 16 * plane_idx));
        let scale = read::<f32>(scales + 4 * plane_idx);
        let mut out_plane = AlignedF4([0.0; 4]);
        (helpers.clip_pack)(&mut out_plane.0, &raw_plane.0, raw_plane.0[3], scale);
        out_plane.0
    }
}

// SAFETY: the caller pins the descriptor array and owners until the original
// collector runs. The same helpers expand a descriptor into aligned storage.
pub(super) unsafe fn collect(
    helpers: &Helpers,
    sources: usize,
    count: usize,
    origin: [f32; 3],
    angle: f32,
    out: &mut Vec<LightRecord>,
) {
    out.clear();
    for i in 0..count.min(MAX_PC_LIGHTS) {
        let desc = sources + SOURCE_DESC_STRIDE * i;
        let flags = unsafe { read::<u8>(desc + 0x1f) };
        if (flags & 2) == 0 {
            continue;
        }
        let owner0 = unsafe { read::<usize>(desc) };
        let owner1 = unsafe { read::<usize>(desc + 0x08) };
        let owner2 = unsafe { read::<usize>(desc + 0x10) };
        if owner0 == 0 || owner1 == 0 {
            continue;
        }
        let type_arr = unsafe { read::<usize>(owner1 + 0x90) };
        if type_arr == 0 {
            continue;
        }
        let idx = u32::from(unsafe { read::<u16>(desc + 0x1c) });
        let kind = unsafe { read::<u8>(type_arr + idx as usize) };
        if kind != SPOT as u8 {
            continue;
        }
        let weight = unsafe { read::<u8>(desc + 0x1e) };
        let weight_f = f32::from(weight) * (1.0f32 / 255.0f32);
        let mut expanded = ExpandedLight::zeroed();
        let ret =
            unsafe { (helpers.expand)(owner0, owner1, idx, flags & 1, &mut expanded, weight_f, 1) };
        if ret == 0.0 || !ret.is_finite() {
            continue;
        }
        let weather_radius = unsafe { (helpers.radius)(&expanded) };
        if !weather_radius.is_finite() || weather_radius <= 1e-4 {
            continue;
        }
        let pos_world = expanded.read_f32x3(0x00);
        let pos_rel = [
            pos_world[0] - origin[0],
            pos_world[1] - origin[1],
            pos_world[2] - origin[2],
        ];
        let exp_kind = expanded.read_u32(0x84);
        let raw_radius = expanded.read_f32(0x40);
        let capsule_len = expanded.read_f32(0x70);
        if !passes_angular_cull(exp_kind, raw_radius, capsule_len, pos_rel, angle) {
            continue;
        }
        let clip_plane = unsafe { read_clip_plane(helpers, owner0, owner2, idx as usize) };
        if let Some(rec) = pack(
            &expanded,
            weather_radius,
            clip_plane,
            origin,
            flags,
            stable_light_id(owner0, owner1, idx),
        ) {
            out.push(rec);
        }
    }
}

unsafe fn publish(angle: f32) {
    let rt = runtime();
    let base = rt.base;
    // SAFETY: verified title helpers, live only at the primary collector edge.
    unsafe {
        let gate: unsafe extern "system" fn() -> u8 = std::mem::transmute(base + COLLECTOR_GATE);
        if gate() == 0 {
            return;
        }
        let origin = read(base + VIEWPORT_ORIGIN + VIEWPORT_STRIDE * slot().unwrap_or(0));
        let count = read::<u32>(base + SOURCE_COUNT) as usize;
        if count > MAX_PC_LIGHTS {
            tracing::warn!(
                count,
                "PT: light source list exceeds the 40000 descriptor limit"
            );
        }
        let helpers = Helpers {
            expand: std::mem::transmute(base + EXPAND),
            radius: std::mem::transmute(base + WEATHER_RADIUS),
            clip_index: std::mem::transmute(base + CLIP_INDEX),
            clip_pack: std::mem::transmute(base + CLIP_PACK),
        };
        let mut records = std::mem::take(&mut *scratch());
        collect(&helpers, base + SOURCES, count, origin, angle, &mut records);
        // Publish empty frames too. The backend may swap in its old staging buffer.
        rt.backend.publish_lights(
            &mut records,
            origin,
            GENERATION.fetch_add(1, Relaxed),
            count.min(MAX_PC_LIGHTS),
        );
        *scratch() = records;
    }
}

type Collector =
    unsafe extern "system" fn(usize, usize, usize, f32, u32, usize, u8, u8, f32, u8) -> usize;

// The fourth argument must stay in XMM3. Forward all six stack arguments and
// the original return value, even when collection was refused.
macro_rules! forward {
    ($name:ident, $primary:literal) => {
        pub(super) unsafe extern "system" fn $name(
            a: usize,
            b: usize,
            c: usize,
            cull: f32,
            cap: u32,
            dst: usize,
            p7: u8,
            p8: u8,
            angle: f32,
            p10: u8,
        ) -> usize {
            let rt = runtime();
            unsafe {
                if rt.backend.is_active() && rt.backend.work_mode().uncapped_lights {
                    if $primary {
                        publish(angle);
                    } else {
                        rt.backend.second_collector();
                    }
                }
                let original: Collector = std::mem::transmute(rt.base + COLLECTOR);
                original(a, b, c, cull, cap, dst, p7, p8, angle, p10)
            }
        }
    };
}
forward!(collector, true);
forward!(second_collector, false);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_memory_stays_when_tracing_stops() {
        *scratch() = Vec::with_capacity(MAX_PC_LIGHTS);
        reset();
        let kept = scratch().capacity();
        assert_eq!(kept == 0, crate::render::pt::cpu_opt_enabled());
        *scratch() = Vec::new();
    }
}
