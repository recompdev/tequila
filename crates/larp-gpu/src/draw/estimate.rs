//! What the light estimate (`crate::estimate`) takes from the title's dispatches: right behind
//! one of the programs it follows, the views the program had at the places Darner knows, among
//! what the program reads and writes, looked at closely, and the passes recorded on the same
//! list with views of ours of the same textures.
//!
//! No barrier is recorded for textures: the title's program has just used the same
//! subresources through its own views, so their layouts hold what the passes do. The depth the
//! light of surfaces was resolved by is copied right there, for the reflections: behind their
//! program the title has it open for drawing, or in a layout only lists not yet submitted tell.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use larp_shader::{ResourceType, RootType};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::{Root, State};
use crate::descriptor::View;
use crate::estimate::{self, Camera, Place, Role, Wanted};
use crate::host::HostList;
use crate::object::This;
use crate::pipeline::host::{HostPipeline, Stage};
use crate::resource::HostTexture;

/// A title texture the passes use, and where the program had it.
struct Found {
    copy: Arc<HostTexture>,
    desc: D3D12_RESOURCE_DESC,
    at: Place,
}

/// The picture the title last resolved the light of surfaces of.
struct Scene {
    size: [u32; 2],
    frame: u64,
    /// Its depth, once `State::keep_depth` has kept it.
    depth: Option<Arc<HostTexture>>,
}
static SCENE: Mutex<Option<Scene>> = Mutex::new(None);

/// Said once a role and a reason (by its number), for a run's log.
fn why(role: Role, number: u32, what: impl FnOnce() -> String) {
    static SAID: [AtomicU32; estimate::ROLES] = [const { AtomicU32::new(0) }; estimate::ROLES];
    if SAID[role as usize].fetch_or(1 << number, Relaxed) & 1 << number == 0 {
        tracing::info!("light estimate: nothing after the program of {}: {}", role.name(), what());
    }
}

impl State {
    /// Behind the dispatch of `p`, recorded just now: what of ours follows it. Then the list's
    /// compute root signature and pipeline are ours, and the title's are set again at its next
    /// dispatch.
    #[inline]
    pub(super) fn estimate_after(&mut self, list: &HostList, p: &HostPipeline) {
        let Some(role) = p.stages.first().and_then(|s| s.shader.followed()) else { return };
        let wanted = Wanted::now();
        if wanted.follows(role) && self.estimate_follow(list, &p.stages[0], role, &wanted) {
            list.note_gpu_work();
            self.host_compute_lost();
        }
    }

    fn estimate_follow(&mut self, list: &HostList, stage: &Stage, role: Role, wanted: &Wanted) -> bool {
        match role {
            Role::Probes => return self.answer_probes(list, stage, wanted),
            Role::Measures => return self.light_measured(list, stage, wanted),
            _ => {}
        }
        let layer = self.first_constant(stage);
        if role == Role::Misses && (layer > estimate::SEEN_THROUGH || layer == estimate::SEEN_THROUGH && !wanted.glass) {
            return false;
        }
        // (Only glass has a share of the sky of its own.)
        let wanted = &Wanted { glass_sky: if layer == estimate::SEEN_THROUGH { wanted.glass_sky } else { 1.0 }, ..*wanted };
        let image = match self.picture(stage, role, estimate::written(role, wanted.probes)) {
            Ok(image) => image,
            Err(what) => {
                why(role, 0, || format!("{what}; it has {}", self.tables_of(stage)));
                return false;
            }
        };
        let size = [image.desc.Width as u32, image.desc.Height];
        let (mut depth, mut camera, mut scene) = (None, None, false);
        if role.resolves() {
            let Some(found) = self.depth_of(stage, estimate::DEPTH_OF_RESOLVES, &image.desc, false) else {
                why(role, 1, || format!("no depth of {}x{}; it has {}", size[0], size[1], self.tables_of(stage)));
                return false;
            };
            {
                let mut scene = SCENE.lock().unwrap_or_else(|e| e.into_inner());
                let depth = scene.take().filter(|s| s.size == size).and_then(|s| s.depth);
                *scene = Some(Scene { size, frame: crate::frame::current(), depth });
            }
            if wanted.remembering() {
                camera = self.camera_at(stage, &estimate::CAMERA);
                if camera.is_none() {
                    why(role, 2, || "no camera is known there; the passes go on without".to_owned());
                }
            }
            depth = Some(found);
        } else if role == Role::Misses {
            // The depth among the program's own textures is that of water and glass, and empty
            // where there are none: for all else it is the scene's.
            if layer == estimate::OPAQUE {
                depth = scene_depth(&image.desc);
                scene = depth.is_some();
                if scene && wanted.remembers {
                    camera = self.camera_at(stage, &estimate::CAMERA_OF_MISSES);
                }
            }
            if depth.is_none() {
                depth = self.depth_of(stage, estimate::DEPTH_OF_MISSES, &image.desc, true);
            }
            if depth.is_none() && !wanted.fill {
                return false;
            }
        }
        let rays = (role == Role::Misses).then(|| self.rays_of(stage, &image.desc)).flatten();
        if role == Role::Misses && rays.is_none() && wanted.indoors != wanted.outdoors {
            // Without the title's word there is no telling rooms from the street.
            why(role, 3, || format!("not known what is indoors; it has {}", self.tables_of(stage)));
            return false;
        }
        let Some(views) = self.estimate_views(list, role, &image, depth.as_ref(), rays.as_ref().map(|(f, format)| (f, *format))) else {
            return false;
        };
        let recorded = if role == Role::Misses && depth.is_none() {
            estimate::record_around(list, wanted, &views)
        } else {
            estimate::record(list, role, wanted, camera, scene, &views)
        };
        if recorded {
            said_found(role, stage, list.compute, &image, depth.as_ref(), rays.is_some(), camera.is_some(), scene);
            if role.resolves() && wanted.reflects() && let Some(depth) = &depth {
                self.keep_depth(list, wanted, depth);
            }
        }
        recorded
    }

    /// The depth a program resolved the light of surfaces by is kept for the reflections.
    fn keep_depth(&mut self, list: &HostList, wanted: &Wanted, depth: &Found) {
        let size = [depth.desc.Width as u32, depth.desc.Height];
        let kept = SCENE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|s| s.depth.clone());
        let kept = kept.or_else(|| {
            let made = estimate::kept_depth(size)?;
            crate::host::name(&made, || format!("the scene's depth for reflections {}x{}", size[0], size[1]));
            Some(Arc::new(HostTexture::own(made, D3D12_RESOURCE_STATE_COMMON.0 as u32)))
        });
        let Some(copy) = kept else { return };
        // SAFETY: a live resource; GetDesc only reads.
        let desc = unsafe { copy.texture.GetDesc() };
        let to = Found { copy, desc, at: (usize::MAX, 0) };
        let Some(views) = self.estimate_views(list, Role::Resolves, &to, Some(depth), None) else { return };
        if estimate::record_depth(list, wanted, &views)
            && let Some(scene) = SCENE.lock().unwrap_or_else(|e| e.into_inner()).as_mut().filter(|s| s.size == size)
        {
            scene.depth = Some(to.copy);
        }
    }

    /// What the program has at a place, if it reads (or writes) something of `kind` there.
    fn view_of(&self, stage: &Stage, kind: ResourceType, (slot, dword): Place) -> Option<View> {
        let there = stage.translated().used.iter().any(|u| {
            u.kind == kind && u.root == RootType::Table && usize::from(u.slot) == slot && u.table_offset_dwords == dword
        });
        let Some(&Root::Table(table)) = self.roots_ref(true).get(slot) else { return None };
        let view = there.then(|| crate::descriptor::view(table + u64::from(dword) * 4)).flatten()?;
        // (A view of a texture the title placed in memory itself, as that of the texture made for it.)
        Some(crate::descriptor::host::placed_texture(&view).unwrap_or(view))
    }

    /// The first root constant of the program, `u32::MAX` where there is none.
    fn first_constant(&self, stage: &Stage) -> u32 {
        let slot = stage.translated().used.iter().find(|u| u.root == RootType::Constants).map(|u| usize::from(u.slot));
        match slot.and_then(|slot| self.roots_ref(true).get(slot)) {
            Some(Root::Constants(c)) => c.first().copied().unwrap_or(u32::MAX),
            _ => u32::MAX,
        }
    }

    /// The picture (or volume) the program writes that ours go over.
    fn picture(&self, stage: &Stage, role: Role, usual: Place) -> Result<Found, String> {
        let at = |place: Place| -> Result<Found, String> {
            let Some(View::Unordered(resource, _, words)) = self.view_of(stage, ResourceType::Uav, place) else {
                return Err(format!("it writes no texture at {place:?}"));
            };
            if role.volume() && !estimate::whole_volume(words.as_ref()) || estimate::first_level(words.as_ref(), true) != 0 {
                return Err(format!("the view at {place:?} is of a part"));
            }
            let copy = crate::resource::host_copy(resource as This).ok_or_else(|| format!("no host texture at {place:?}"))?;
            // SAFETY: a live resource; GetDesc only reads.
            let desc = unsafe { copy.texture.GetDesc() };
            if !estimate::image_fits(role, &desc) {
                return Err(format!("another texture at {place:?}, {}", shape(&desc)));
            }
            Ok(Found { copy, desc, at: place })
        };
        // (Variants of the program of reflections have their picture at other places.)
        at(usual).or_else(|what| {
            let others = stage.translated().used.iter().filter(|u| u.kind == ResourceType::Uav && u.root == RootType::Table);
            let mut others = others.map(|u| (usize::from(u.slot), u.table_offset_dwords)).filter(|&p| role == Role::Misses && p != usual);
            others.find_map(|p| at(p).ok()).ok_or(what)
        })
    }

    /// The first depth of the picture's size among what the program reads, at its usual place or
    /// any other (that place may show the stencil plane).
    fn depth_of(&self, stage: &Stage, usual: Place, image: &D3D12_RESOURCE_DESC, reflections: bool) -> Option<Found> {
        let at = |place: Place| -> Option<Found> {
            let View::Shader(resource, words) = self.view_of(stage, ResourceType::Srv, place)? else { return None };
            if estimate::stencil_view(words.as_ref()) || estimate::first_level(words.as_ref(), false) != 0 {
                return None;
            }
            let copy = crate::resource::host_copy(resource as This)?;
            // SAFETY: a live resource; GetDesc only reads.
            let desc = unsafe { copy.texture.GetDesc() };
            estimate::depth_fits(&desc, image, reflections).then_some(Found { copy, desc, at: place })
        };
        at(usual).or_else(|| {
            let read = stage.translated().used.iter().filter(|u| u.kind == ResourceType::Srv && u.root == RootType::Table);
            read.map(|u| (usize::from(u.slot), u.table_offset_dwords)).filter(|&p| p != usual).find_map(at)
        })
    }

    /// What is said of the surface each ray of the reflections is of, and the format to view it in.
    fn rays_of(&self, stage: &Stage, image: &D3D12_RESOURCE_DESC) -> Option<(Found, DXGI_FORMAT)> {
        let View::Shader(resource, words) = self.view_of(stage, ResourceType::Srv, estimate::RAYS)? else { return None };
        let copy = crate::resource::host_copy(resource as This).filter(|_| estimate::first_level(words.as_ref(), false) == 0)?;
        // SAFETY: a live resource; GetDesc only reads.
        let desc = unsafe { copy.texture.GetDesc() };
        let format = estimate::rays_fit(&desc, image)?;
        Some((Found { copy, desc, at: estimate::RAYS }, format))
    }

    /// The camera the program works for.
    fn camera_at(&self, stage: &Stage, places: &[Place]) -> Option<Camera> {
        places.iter().find_map(|&place| {
            let bytes = crate::rrraw::constants::<{ estimate::CAMERA_BYTES }>(self.view_of(stage, ResourceType::Cbv, place));
            Camera::of(&bytes?)
        })
    }

    /// The bytes the program has at a place: their host address and how many. The bind of the
    /// title's dispatch has just brought them up to date and holds them in the list.
    fn bytes_at(&self, stage: &Stage, kind: ResourceType, place: Place) -> Option<(u64, u64)> {
        let (copy, address, bytes) = crate::descriptor::host::buffer_copy(&self.view_of(stage, kind, place)?)?;
        let there = copy.left(address).min(bytes);
        (there != 0).then(|| (copy.gpu(address), there))
    }

    /// Behind the program that gives rays of the title's probes that found nothing the sky's
    /// light: that of what was seen where they go.
    fn answer_probes(&mut self, list: &HostList, stage: &Stage, wanted: &Wanted) -> bool {
        let role = Role::Probes;
        let Some(size) = SCENE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|s| s.size) else {
            return false;
        };
        let Some(camera) = self.camera_at(stage, &estimate::CAMERA_OF_PROBES) else {
            why(role, 0, || format!("no camera is known there; it has {}", self.tables_of(stage)));
            return false;
        };
        let (lists, word) = estimate::LISTS_OF_PROBES;
        let end = word as usize + 4;
        let constants = self.view_of(stage, ResourceType::Cbv, lists);
        let stride = crate::rrraw::constants::<80>(constants).map(|b| u32::from_le_bytes([b[end - 4], b[end - 3], b[end - 2], b[end - 1]]));
        let light = self.bytes_at(stage, ResourceType::Uav, estimate::written(role, true));
        let read = estimate::READ_OF_PROBES.map(|place| self.bytes_at(stage, ResourceType::Srv, place));
        let (Some(stride), Some(light), [Some(a), Some(b), Some(c), Some(d), Some(e), Some(f)]) = (stride, light, read) else {
            why(role, 1, || {
                let missing: Vec<_> = estimate::READ_OF_PROBES.iter().zip(&read).filter(|r| r.1.is_none()).map(|r| r.0).collect();
                format!("not the buffers it knows (stride {stride:?}, light {}, missing {missing:?}); it has {}", light.is_some(), self.tables_of(stage))
            });
            return false;
        };
        let which = stride.wrapping_mul(self.first_constant(stage));
        if u64::from(which) * 2 + 2 > a.1 {
            why(role, 2, || format!("its list {which} is past the {} bytes of lists", a.1));
            return false;
        }
        // (As many rays as there may be; those past the list's end do nothing.)
        let most = u32::try_from(light.1 / 4).unwrap_or(u32::MAX);
        let recorded = estimate::record_answer(list, wanted, camera, size, which, [a, b, c, d, e, f, light].map(|s| s.0), most);
        if recorded {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!(program = %stage.shader.hash, which, most, compute = list.compute, "light estimate: the rays of the title's probes are answered")
            });
        }
        recorded
    }

    /// The light the title measured is no less than the light around.
    fn light_measured(&mut self, list: &HostList, stage: &Stage, wanted: &Wanted) -> bool {
        let Some((at, bytes)) = self.bytes_at(stage, ResourceType::Uav, estimate::written(Role::Measures, true)) else {
            why(Role::Measures, 0, || format!("it writes no bytes where it is known to; it has {}", self.tables_of(stage)));
            return false;
        };
        let places = self.first_constant(stage).min(u32::try_from(bytes / estimate::MEASURED).unwrap_or(u32::MAX));
        let Some((_, host)) = self.estimate_heap() else { return false };
        estimate::record_measured(list, wanted, at, places, host.gpu_handle(0))
    }

    /// The view heap of the program just dispatched, which is set in the list.
    fn estimate_heap(&self) -> Option<(usize, &'static crate::descriptor::host::HostHeap)> {
        if self.host_heaps != self.heaps {
            return None;
        }
        let heap = self.view_heap()?.1;
        Some((std::ptr::from_ref(heap) as usize, heap.host()?))
    }

    /// Views of ours, in slots of the list's own.
    fn estimate_views(
        &mut self,
        list: &HostList,
        role: Role,
        image: &Found,
        depth: Option<&Found>,
        rays: Option<(&Found, DXGI_FORMAT)>,
    ) -> Option<estimate::Views> {
        let (key, host) = self.estimate_heap()?;
        let device = crate::host::host().map(|h| &h.device)?;
        let mut read = |texture: Option<(&Found, DXGI_FORMAT)>| {
            let slot = self.single(key, host)?;
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: texture.map_or(DXGI_FORMAT_R32_FLOAT, |t| t.1),
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: 0, ResourceMinLODClamp: 0.0 },
                },
            };
            let texture = texture.map(|t| &t.0.copy.texture);
            // SAFETY: a slot of the bound view heap that this list holds; a live texture (kept
            // below) of a format that is read so, or none.
            unsafe { device.CreateShaderResourceView(texture, Some(&desc), host.cpu(slot)) };
            crate::shows::wrote(host.cpu(slot), texture, "as the light estimate reads it");
            if let Some(texture) = texture {
                list.keep(texture);
            }
            Some(host.gpu_handle(slot))
        };
        let depth_view = read(depth.and_then(|d| Some((d, estimate::depth_read_format(d.desc.Format)?))))?;
        let rays = match rays {
            Some(rays) => Some(read(Some(rays))?),
            None => None,
        };
        let desc = if role.volume() {
            D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: image.desc.Format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE3D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture3D: D3D12_TEX3D_UAV { MipSlice: 0, FirstWSlice: 0, WSize: u32::MAX },
                },
            }
        } else {
            D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: image.desc.Format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
            }
        };
        let write = self.single(key, host)?;
        // SAFETY: as above.
        unsafe { device.CreateUnorderedAccessView(&image.copy.texture, None::<&ID3D12Resource>, Some(&desc), host.cpu(write)) };
        crate::shows::wrote(host.cpu(write), Some(&image.copy.texture), "as the light estimate writes it");
        list.keep(&image.copy.texture);
        let size = [image.desc.Width as u32, image.desc.Height];
        Some(estimate::Views {
            depth: depth_view,
            rays,
            image: host.gpu_handle(write),
            size,
            slices: if role.volume() { u32::from(image.desc.DepthOrArraySize) } else { 1 },
            depth_size: depth.map_or(size, |d| [d.desc.Width as u32, d.desc.Height]),
        })
    }

    /// What the program's tables hold, for the log.
    fn tables_of(&self, stage: &Stage) -> String {
        let used = stage.translated().used.iter().filter(|u| u.root == RootType::Table && u.kind != ResourceType::Sampler);
        used.take(32)
            .map(|u| {
                let place = (usize::from(u.slot), u.table_offset_dwords);
                format!("{:?}{place:?} {}", u.kind, described(self.view_of(stage, u.kind, place)))
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// The scene's depth for reflections in the picture `image` of its size or half of it: the one
/// the light of surfaces was last resolved by, within the last two frames.
fn scene_depth(image: &D3D12_RESOURCE_DESC) -> Option<Found> {
    let copy = {
        let scene = SCENE.lock().unwrap_or_else(|e| e.into_inner());
        scene.as_ref().filter(|s| crate::frame::current().abs_diff(s.frame) <= 2)?.depth.clone()?
    };
    // SAFETY: a live resource; GetDesc only reads.
    let desc = unsafe { copy.texture.GetDesc() };
    if !estimate::depth_fits(&desc, image, true) {
        why(Role::Misses, 4, || format!("the scene's depth is no depth for it ({}, of {}); its own is taken", shape(&desc), shape(image)));
        return None;
    }
    Some(Found { copy, desc, at: (usize::MAX, 0) })
}

/// Once a program: what was found.
#[allow(clippy::too_many_arguments)] // what the line says
fn said_found(role: Role, stage: &Stage, compute: bool, image: &Found, depth: Option<&Found>, rays: bool, camera: bool, scene: bool) {
    static SAID: Mutex<Vec<(u64, u8)>> = Mutex::new(Vec::new());
    static COUNT: AtomicU32 = AtomicU32::new(0);
    // (Enough for every program with and without each of what there may be.)
    if COUNT.load(Relaxed) >= 48 {
        return;
    }
    let bits = u8::from(depth.is_some()) | u8::from(rays) << 1 | u8::from(camera) << 2 | u8::from(scene) << 3 | u8::from(compute) << 4;
    thread_local!(static HERE: std::cell::RefCell<Vec<(u64, u8)>> = const { std::cell::RefCell::new(Vec::new()) });
    let key = (u64::from_str_radix(&stage.shader.hash, 16).unwrap_or(0), bits);
    if HERE.with_borrow_mut(|here| here.contains(&key) || { here.push(key); false }) {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&key) {
        return;
    }
    said.push(key);
    COUNT.fetch_add(1, Relaxed);
    tracing::info!(
        program = %stage.shader.hash,
        picture = %format_args!("{:?} {}", image.at, shape(&image.desc)),
        depth = %depth.map_or("none".to_owned(), |d| if scene { format!("the scene's {}", shape(&d.desc)) } else { format!("{:?} {}", d.at, shape(&d.desc)) }),
        rays, camera, compute,
        "light estimate: passes recorded behind the program of {}", role.name()
    );
}

fn shape(d: &D3D12_RESOURCE_DESC) -> String {
    format!("{}x{}x{} format {} dimension {}", d.Width, d.Height, d.DepthOrArraySize, d.Format.0, d.Dimension.0)
}

fn described(view: Option<View>) -> String {
    let texture = |r: usize| match crate::resource::host_copy(r as This) {
        // SAFETY: a live resource; GetDesc only reads.
        Some(copy) => shape(&unsafe { copy.texture.GetDesc() }),
        None => "a buffer or no host texture".to_owned(),
    };
    match view {
        None => "nothing".to_owned(),
        Some(View::Shader(r, words)) => format!("{}{}", if estimate::stencil_view(words.as_ref()) { "stencil of " } else { "" }, texture(r)),
        Some(View::Unordered(r, _, _)) => texture(r),
        Some(View::Placed(..)) => "placed memory".to_owned(),
        Some(View::Constant(_, size)) => format!("constants of {size}"),
        Some(View::Sampler(_) | View::ConsoleSampler(_)) => "a sampler".to_owned(),
    }
}
