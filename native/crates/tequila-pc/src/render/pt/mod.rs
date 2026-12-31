// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
//! Native path tracing. The title publishes scene identities only. Recording, descriptor
//! allocation, synchronization and lifetime are owned by the Native renderer.
#[cfg(retail_pt_hooks)]
pub(in crate::render) mod backend;
mod camera;
mod config;
mod frontdoor;
mod gpu;
pub mod lights;
pub mod live_shaders;
pub mod plants;
pub mod probe_step1;
pub mod probe_timing;
pub mod radiance_cache;
pub mod reservoir;
mod reuse;
pub mod scene;
mod slot_table;
pub mod sun;
mod switches;
pub use radiance_cache::{pt_radiance_cache_enabled, set_pt_radiance_cache_enabled};
pub use reservoir::{pt_reservoirs_enabled, set_pt_reservoirs_enabled};

use super::{hooks, recorder::Renderer, textures::Tex};
use camera::{Frame, Lens, NearSphere};
pub use config::{ProfileMode, boot_override, boot_profile_mode, note_profile_var, profile_vars};
pub use frontdoor::*;
pub use scene::{
    LiveExposure, PinnedHitScene, PtSceneMetaCbv, PtSlotMeta, hit_probe_enabled, hit_probe_mode, pinned_hit_scene,
    publish_hit_scene,
};
use std::{sync::Arc, time::Instant};
pub use switches::*;
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};

#[cfg(test)]
mod tests;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Lane {
    Sun = 0,
    Indirect = 1,
    Guide = 2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}
impl Camera {
    fn lens(&self, size: [u32; 2], jitter: [f32; 2]) -> Option<Lens> {
        // The title can swap the near and far fields for inverted depth.
        let (near, far) = (self.near.min(self.far), self.near.max(self.far));
        if self.near.is_nan()
            || self.far.is_nan()
            || !self.matrix.iter().flatten().all(|v| v.is_finite())
            || !(far.min(1e30) > near
                && near > 0.0
                && (0.01..3.1).contains(&self.fov_degrees.to_radians())
                && (0.1..10.0).contains(&self.aspect))
        {
            return None;
        }
        let mut view = [[0.0; 4]; 4];
        for (i, axis) in self.matrix[..3].iter().enumerate() {
            for (j, other) in self.matrix[..=i].iter().enumerate() {
                let dot: f32 = (0..3).map(|k| axis[k] * other[k]).sum();
                if (dot - f32::from(i == j)).abs() > 0.02 {
                    return None;
                }
            }
            for j in 0..3 {
                view[j][i] = if i == 2 { -axis[j] } else { axis[j] };
            }
        }
        let mut clip = [[0.0; 4]; 4];
        clip[1][1] = (self.fov_degrees.to_radians() * 0.5).tan().recip();
        clip[0][0] = clip[1][1] / self.aspect;
        if far >= 1e30 {
            clip[3][2] = near;
        } else {
            clip[2][2] = -near / (far - near);
            clip[3][2] = -far * clip[2][2];
        }
        Lens::of_matrices(&[view, clip], size, jitter, true)
    }
}
fn seconds() -> f32 {
    static FIRST: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    FIRST.get_or_init(Instant::now).elapsed().as_secs_f32()
}
pub fn owner_changed() {
    clear_work();
    reuse::release_unasked();
}

fn texture(r: &Renderer, id: usize, written: bool, size: [u32; 2]) -> Result<Arc<Tex>, Refusal> {
    texture_named(r, "probe", id, written, size)
}

fn texture_named(r: &Renderer, role: &'static str, id: usize, written: bool, size: [u32; 2]) -> Result<Arc<Tex>, Refusal> {
    use super::resources::{self, What};
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    if id == 0 {
        return Err(Refusal::NoTarget);
    }
    let tex = r.texture(id, written).or_else(|| {
        if let Some(What::Texture { address, .. }) = resources::what(id)
            && address != 0
        {
            let alias = r.textures.target_at(address).or_else(|| r.textures.copied_at(address))?;
            r.textures.get(alias)
        } else {
            None
        }
    });
    let Some(tex) = tex else {
        static LOGGED: AtomicBool = AtomicBool::new(false);
        if !LOGGED.swap(true, Relaxed) {
            let what = resources::what(id);
            let (addr, target_at, copied_at) = match what {
                Some(What::Texture { address, .. }) if address != 0 => (
                    address,
                    r.textures.target_at(address).unwrap_or(0),
                    r.textures.copied_at(address).unwrap_or(0),
                ),
                _ => (0, 0, 0),
            };
            tracing::warn!(
                role,
                id = format_args!("{id:#x}"),
                written,
                ?size,
                ?what,
                addr = format_args!("{addr:#x}"),
                target_at = format_args!("{target_at:#x}"),
                copied_at = format_args!("{copied_at:#x}"),
                "Native PT surface lookup refused"
            );
        }
        return Err(Refusal::Surface);
    };
    if !gpu::fits(&tex.resource, size) {
        return Err(Refusal::Layout);
    }
    Ok(tex)
}

fn typed(r: &Renderer, handle: u64, object: usize, tex: &Tex) -> Result<DXGI_FORMAT, Refusal> {
    use super::records::Says;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static LOGGED: AtomicBool = AtomicBool::new(false);
    let fail = |why: &'static str, extra: u64| -> Refusal {
        if !LOGGED.swap(true, Relaxed) {
            tracing::warn!(
                why,
                handle = format_args!("{handle:#x}"),
                object = format_args!("{object:#x}"),
                tex_id = tex.id,
                tex_format = tex.format,
                extra = format_args!("{extra:#x}"),
                "Native PT typed view refused"
            );
        }
        Refusal::Format
    };
    hooks::pt_slot(handle).ok_or_else(|| fail("outside_persistent_heap", 0))?;
    // SAFETY: a checked persistent record supplied by the title for this dispatch.
    let says = unsafe { r.views.read(handle) };
    let (format, unordered) = match says {
        Some(Says::Shader { resource, desc }) if resource.object == object => (desc.map_or(0, |d| d[0]), false),
        Some(Says::Unordered { resource, desc }) if resource.object == object => (desc.map_or(0, |d| d[0]), true),
        Some(Says::Placed { unordered, resource, desc }) if resource[0] != 1 => {
            let address = r.space.title_address(u64::from(desc[10]) | u64::from(desc[11]) << 32);
            let resolved = r.textures.target_at(address).or_else(|| r.textures.copied_at(address));
            let matches = resolved == Some(object)
                || resolved.and_then(|o| r.textures.get(o)).is_some_and(|t| t.id == tex.id);
            if !matches {
                return Err(fail("placed_object_mismatch", resolved.unwrap_or(0) as u64));
            }
            (desc[0], unordered)
        }
        Some(Says::Shader { resource, .. }) => return Err(fail("shader_object_mismatch", resource.object as u64)),
        Some(Says::Unordered { resource, .. }) => return Err(fail("unordered_object_mismatch", resource.object as u64)),
        Some(Says::Placed { resource, .. }) => return Err(fail("placed_buffer", u64::from(resource[0]))),
        Some(Says::Constant { .. }) => return Err(fail("constant_record", 0)),
        None => return Err(fail("empty_record", 0)),
    };
    tex.view_format(format, unordered, 0)
        .map(|f| DXGI_FORMAT(f as i32))
        .ok_or_else(|| fail("view_format_none", u64::from(format)))
}

fn record(command: usize, request: LightFallback, input: Option<&Light>) -> Result<(), Refusal> {
    let owner = indirect_owner().ok_or(Refusal::GiGatesOff)?;
    let LightFallback {
        size,
        ids,
        handles,
        scene,
        is_sun,
    } = request;
    if size.iter().any(|n| !(11..=16384).contains(n)) {
        return Err(Refusal::Surface);
    }
    let lane = if is_sun { Lane::Sun } else { Lane::Indirect };
    let mut outcome = Err(Refusal::NoContext);
    hooks::recording(command, |rec| {
        outcome = (|| {
            let r = rec.renderer();
            let stock = texture_named(&r, "stock", ids[2], true, size)?;
            let output = texture_named(&r, "output", ids[3], true, size)?;
            let stock_format = typed(&r, handles[0], ids[2], &stock)?;
            if typed(&r, handles[1], ids[3], &output)? != lane.format()
                || stock_format != lane.format() && (is_sun || stock_format != DXGI_FORMAT_R9G9B9E5_SHAREDEXP)
                || stock.id == output.id
            {
                return Err(Refusal::Format);
            }
            if input.is_none() && stock_format == lane.format() {
                // SAFETY: distinct, matching single-subresource textures, both at home.
                return unsafe {
                    rec.aside(&[stock.clone(), output.clone()], |list| {
                        list.CopyResource(&output.resource, &stock.resource)
                    })
                }
                .then_some(())
                .ok_or(Refusal::Dispatch);
            }
            let scene = scene.or_else(resolve_current).ok_or(Refusal::NoScene)?;
            let depth = texture_named(&r, "depth", ids[0], false, size)?;
            let normal = texture_named(&r, "normal", ids[1], false, size)?;
            let mut used = vec![depth.clone(), normal.clone(), stock.clone(), output.clone()];
            if used
                .iter()
                .enumerate()
                .any(|(i, t)| used[..i].iter().any(|u| u.id == t.id))
            {
                return Err(Refusal::Layout);
            }
            let depth_view = gpu::depth_view(DXGI_FORMAT(depth.format as i32)).ok_or(Refusal::Format)?;
            if normal.view_format(28, false, 0) != Some(28) {
                return Err(Refusal::Format);
            }
            let reads = [
                (&depth.resource, depth_view),
                (&normal.resource, DXGI_FORMAT_R8G8B8A8_UNORM),
                (&stock.resource, stock_format),
            ];
            let index = input.map_or(0, |v| v.render_id);
            let mut params = config::current(super::frames::now(), owner);
            if owner == config::Owner::Rtao && rtao_half_res_enabled() {
                params = params.rtao_half_params();
            }
            let (viewport, lens, eye, sun, color, hit, exposure) = if let Some(v) = input {
                if !current_view(v.viewport, index) {
                    return Err(Refusal::NoView);
                }
                if !(if is_sun { params.enable_sun } else { params.enable_gi }) {
                    return Err(Refusal::GiGatesOff);
                }
                let dir = v
                    .sun
                    .filter(|v| (0.98..1.02).contains(&v.iter().map(|n| n * n).sum::<f32>()));
                if is_sun && dir.is_none() && params.sun_override == config::Override::None {
                    return Err(Refusal::SunDir);
                }
                let color = v
                    .sun_radiance
                    .filter(|v| v.iter().all(|x| x.is_finite() && *x >= 0.0))
                    .unwrap_or_default();
                (
                    v.viewport,
                    v.camera.lens(size, v.jitter).ok_or(Refusal::NoView)?,
                    Some(std::array::from_fn(|i| v.camera.matrix[3][i])),
                    dir.unwrap_or_default(),
                    color,
                    v.hit_scene,
                    v.exposure,
                )
            } else {
                params.gi_override = config::Override::One;
                params.gi_bounce_strength = 0.0;
                (
                    0,
                    Lens {
                        rays: [[0.; 3]; 3],
                        depth: [1.; 3],
                        inv_size: size.map(|n| 1. / n as f32),
                        jitter: [0.; 2],
                        depth_inverted: true,
                    },
                    None,
                    [0.; 3],
                    [0.; 3],
                    None,
                    None,
                )
            };
            let standalone =
                (owner == config::Owner::Rtao && input.is_some()).then(|| NearSphere::of_live(Some(scene.near_radius)));
            let frame = Frame {
                lane,
                lens,
                size,
                to_sun: sun,
                sun_color: color,
                bound: camera::FAR_BOUND | if is_sun || standalone.is_some() { 0 } else { config::steady_samples() },
                index: index as u32,
                seconds: seconds(),
                params: &params,
                shifts: Default::default(),
                near_radius: scene.near_radius,
                eye,
                standalone,
            };
            let live =
                if matches!(owner, config::Owner::PathTracing(2) | config::Owner::GiOnly) || is_sun || params.bounces()
                {
                    sun::for_depth(&r, depth.id, &mut used)
                } else {
                    Default::default()
                };
            let mut result = Err(Refusal::Dispatch);
            // SAFETY: isolated list with all title surfaces visited in their home layout.
            unsafe {
                rec.aside(&used, |list| {
                    use super::passes::Is;
                    let extra = |from, to| {
                        let all: Vec<_> = used[4..].iter().map(|t| (&t.resource, from, to)).collect();
                        gpu::turn_all(list, gpu_opt_enabled(), &all);
                    };
                    extra(Is::Home, Is::Read);
                    result = gpu::record(
                        &r,
                        list,
                        frame,
                        reads,
                        &output.resource,
                        scene,
                        viewport,
                        hit,
                        exposure,
                        live,
                    );
                    extra(Is::Read, Is::Home);
                })
            };
            result?;
            if input.is_some() {
                use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
                static FIRST_OK: AtomicU8 = AtomicU8::new(0);
                let bit = 1u8 << (lane as u8);
                if FIRST_OK.fetch_or(bit, Relaxed) & bit == 0 {
                    tracing::info!(?lane, ?owner, ?size, "Native PT: first live dispatch succeeded");
                }
            }
            if input.is_some() && is_active() {
                lit(viewport, index, depth.id, scene)
            }
            Ok(())
        })()
    });
    outcome
}

pub fn lighting(command: usize, input: Light) -> bool {
    let request = LightFallback {
        size: input.size,
        ids: input.ids,
        handles: input.handles,
        scene: input.scene,
        is_sun: input.is_sun,
    };
    match record(command, request, Some(&input)) {
        Ok(()) => true,
        Err(why) => {
            record_refusal(why);
            false
        }
    }
}
pub fn lighting_fallback(command: usize, input: LightFallback) -> Result<(), Refusal> {
    record(command, input, None)
}
pub fn record_sun_pass(command: usize, input: Light) -> bool {
    input.is_sun && is_active() && lighting(command, input)
}
pub fn record_indirect_pass(command: usize, input: Light) -> bool {
    !input.is_sun && owns_indirect() && lighting(command, input)
}
pub fn record_rtao_pass(command: usize, input: Light) -> bool {
    !input.is_sun && rtao_running() && lighting(command, input)
}

/// Native RR inputs. Matrices are unjittered, left handed and row major.
/// The third surface holds the stock hit distances and receives the filled guide.
pub struct GuidePass<'a> {
    pub depth_id: u32,
    pub reads: [(&'a ID3D12Resource, DXGI_FORMAT); 3],
    pub camera: [[[f32; 4]; 4]; 2],
    pub size: [u32; 2],
    pub jitter: [f32; 2],
    pub inverted: bool,
}

/// Fill RR guide holes only for the exact scene that lit this depth this frame.
///
/// # Safety
/// The open Native list must own these three distinct, correctly typed textures
/// in their home layout. Keep them alive until the submission retires.
pub unsafe fn record_guide_pass(list: &ID3D12GraphicsCommandList7, input: GuidePass<'_>) -> Result<(), Refusal> {
    if !is_active() {
        return Ok(());
    }
    let GuidePass {
        depth_id,
        reads,
        camera,
        size,
        jitter,
        inverted,
    } = input;
    let Some(scene) = guide_scene(depth_id) else {
        return Ok(());
    };
    let r = hooks::pt_renderer().ok_or(Refusal::NoContext)?;
    let lens = Lens::of_matrices(&camera, size, jitter, inverted).ok_or(Refusal::NoView)?;
    let index = super::frames::now();
    let params = config::current_for_mode(index, runtime_mode());
    if !params.enable_guide_fill {
        return Ok(());
    }
    let frame = Frame {
        lane: Lane::Guide,
        lens,
        size,
        to_sun: [0.; 3],
        sun_color: [0.; 3],
        bound: camera::FAR_BOUND | camera::STOCK_HITS,
        index: index as u32,
        seconds: seconds(),
        params: &params,
        shifts: Default::default(),
        near_radius: scene.near_radius,
        eye: None,
        standalone: None,
    };
    gpu::record(
        r,
        list,
        frame,
        reads,
        reads[2].0,
        scene,
        0,
        None,
        None,
        Default::default(),
    )
}
