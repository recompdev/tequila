//! VK v0.9.2 (GPL-3.0-or-later). Snapshot the water prepass and the two
//! reflection resolves on the direct queue, before their storage is reused.
//! Native table entries are 32 bytes (eight of VK's dwords).
use super::*;
use super::super::passes::{Seen, turn_pair};

const PREPASS: [u64; 2] = [0x0494_59e0_c78e_0d50, 0x1127_6d0c_8bbe_180a];
const RESOLVE: u64 = 0x9a33_a94e_2820_9a2f;
const FALLBACK: u64 = 0x441c_0b39_40dd_fa2d;
const SURFACE: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const GRID: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
const METRES: DXGI_FORMAT = DXGI_FORMAT_R16_FLOAT;
const VECTORS: DXGI_FORMAT = DXGI_FORMAT_R16G16_FLOAT;

const KEEP_WATER: u32 = 1 << 13;
const WATER: u32 = 1 << 14;
const KEEP_RAYS: u32 = 1 << 15;
pub(super) const SCENE_RAYS: u32 = 1 << 16;
const WATER_RAYS: u32 = 1 << 17;
const MOTION: u32 = 1 << 18;
const OBJECTS: u32 = 1 << 19;

fn water() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dlss_inputs::asks("LARP_RR_WATER"))
}

fn rays() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| dlss_inputs::says("LARP_RR_HIT_DISTANCE") && dlss_inputs::says("LARP_RR_GPU_DISTANCE"))
}

pub(super) fn motion() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| rays() && dlss_inputs::says("LARP_RR_SPECULAR_MOTION"))
}

type Pair = [ID3D12Resource; 2];
type Pool = Cache<[u32; 2], Pair>;

#[derive(Clone, Copy, PartialEq)]
struct Picture {
    frame: u64,
    depth: u32,
    render: [u32; 2],
}

struct Prepass {
    picture: Picture,
    source: Option<Weak<Tex>>,
    turn: u32,
    ready: bool,
    resolved: Option<bool>, // true for the primary resolve, false for the fallback
}

#[derive(Default)]
struct Pending {
    view: Option<Picture>,
    scene: Option<Picture>,
    water: Option<Prepass>,
    ambiguous: Option<u64>,
    turn: u32,
}

impl Pending {
    fn begin(&mut self, picture: Picture, source: Option<Weak<Tex>>) -> Option<u32> {
        if self.water.as_ref().is_some_and(|w| w.picture.frame == picture.frame) {
            self.water = None;
            self.ambiguous = Some(picture.frame);
        }
        if self.ambiguous == Some(picture.frame) {
            return None;
        }
        self.turn = (self.turn + 1) & 3;
        self.water = Some(Prepass { picture, source, turn: self.turn, ready: false, resolved: None });
        Some(self.turn)
    }
}

static PENDING: LazyLock<Mutex<Pending>> = LazyLock::new(Default::default);
static SURFACES_KEPT: Mutex<Pool> = Mutex::new(Cache::new());
static SCENE: Mutex<Pool> = Mutex::new(Cache::new());
static WET: Mutex<Pool> = Mutex::new(Cache::new());
static MOVEMENT: Mutex<Cache<[u32; 2], ID3D12Resource>> = Mutex::new(Cache::new());

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    for pool in [&SURFACES_KEPT, &SCENE, &WET] {
        let done = held(pool).poll(retire, pressure, &through);
        drop(done);
    }
    let done = held(&MOVEMENT).poll(retire, pressure, through);
    drop(done);
}

// Each lease spans recording, including the overlapping NGX list. GPU stamps
// reject a reordered writer even when the CPU matched the same frame.
#[derive(Default)]
pub(super) struct Snapshots {
    surface: Option<Arc<Pair>>,
    scene: Option<Arc<Pair>>,
    wet: Option<Arc<Pair>>,
    turn: u32,
    stamp: u32,
}

fn stamp(frame: u64) -> u32 {
    (frame % 0xff_ffff) as u32 + 1 // exactly representable as float
}

pub(super) fn take(w: &Wanted, frame: u64) -> Snapshots {
    let picture = Picture { frame, depth: w.depth.id, render: w.render };
    let mut pending = held(&PENDING);
    pending.view = Some(picture);
    let mut result = Snapshots { stamp: stamp(frame), ..Default::default() };
    if pending.scene.is_some_and(|p| p.frame < frame) {
        pending.scene = None;
    }
    if pending.scene == Some(picture) {
        pending.scene = None;
        result.scene = held(&SCENE).acquire(|s| *s == w.render);
        if result.scene.is_none() {
            note_miss("snapshot pool empty for matching scene resolve");
        }
    } else if let Some(other) = pending.scene.filter(|p| p.frame == frame) {
        note_miss(&format!(
            "scene snapshot depth/size mismatch on frame {frame}: got depth {} {:?}, want depth {} {:?}",
            other.depth, other.render, picture.depth, picture.render
        ));
    }
    if pending.water.as_ref().is_some_and(|p| p.picture.frame < frame) {
        pending.water = None;
    }
    if let Some(pre) = pending.water.take_if(|p| p.picture == picture && p.ready) {
        result.turn = pre.turn;
        result.surface = held(&SURFACES_KEPT).acquire(|s| *s == w.render);
        if pre.resolved.is_some() {
            result.wet = held(&WET).acquire(|s| *s == w.render);
        }
    }
    result
}

fn note_miss(why: &str) {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Relaxed) + 1;
    if n <= 3 || n.is_multiple_of(300) {
        tracing::warn!("Ray Reconstruction: reflection snapshot dropped ({n}): {why}");
    }
}

fn pair(device: &ID3D12Device, pool: &'static Mutex<Pool>, render: [u32; 2], surface: bool) -> Option<Arc<Pair>> {
    let mut cache = held(pool);
    if let Some(lease) = cache.acquire(|s| *s == render) {
        return Some(lease);
    }
    let make = |size, format| texture(device, size, format).ok();
    let pair = if surface {
        [make(render, SURFACE)?, make(render, DXGI_FORMAT_R32_FLOAT)?]
    } else {
        [make([1, 1], GRID)?, make(render, METRES)?]
    };
    Some(cache.install(render, pair))
}

// The auxiliary modes write u0 and optionally u3. Unused UAV slots must
// still have descriptors in Native's fixed table. No additional scratch.
fn auxiliary(device: &ID3D12Device, batch: &Batch, words: &[u32; WORDS], reads: &[Option<Seen>; READS as usize],
    first: Seen, other: Option<Seen>, buffers: [u64; 2]) -> Option<()> {
    let mut slot = held(&PASS);
    let pass = slot.as_mut()?;
    let outputs = [Some(first.0), other.map(|s| s.0)];
    let mut writes = [first; 5];
    writes[3] = other.unwrap_or(first);
    turn_pair(batch.list, outputs, Is::Home, Is::Written);
    pass.run_with(device, batch, words, reads, &writes, &buffers, [words[0], words[1]].map(|n| n.div_ceil(8)));
    turn_pair(batch.list, outputs, Is::Written, Is::Home);
    Some(())
}

impl Recorder {
    // SAFETY: as for tell_of_rays. Accept only a whole 2D view of plane and mip zero.
    unsafe fn reflection_view(&mut self, pipe: Pipe, slot: u8, entry: u32, write: bool) -> Option<(Arc<Tex>, DXGI_FORMAT)> {
        let (object, desc) = match unsafe { self.says(pipe, slot, entry) }? {
            Says::Shader { resource, desc } if !write => (resource.object, desc),
            Says::Unordered { resource, desc } if write => (resource.object, desc),
            _ => return None,
        };
        let tex = self.shared().textures.get(object)?;
        let (v, part) = tex.view(desc.as_ref(), write)?;
        let channels = if v[0] == 28 { 0xfff } else { 7 };
        let swizzled = !write && (v[2] ^ D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING) & channels != 0;
        if swizzled || v[1] != D3D12_SRV_DIMENSION_TEXTURE2D.0 as u32 || part.first_mip != 0 || part.plane != 0 || tex.title.samples > 1 || tex.title.depth != 1 {
            return None;
        }
        Some((tex, DXGI_FORMAT(v[0] as i32)))
    }

    unsafe fn capture_water(&mut self, pipe: Pipe) -> Option<()> {
        let r = self.shared();
        let frame = r.space.frames();
        // SAFETY: the prepass has just used these descriptors.
        let (surface, sf) = unsafe { self.reflection_view(pipe, 1, 9, false) }?;
        let (depth, df) = unsafe { self.reflection_view(pipe, 1, 3, false) }?;
        let render = size(&surface);
        if sf != SURFACE || !matches!(df.0, 21 | 41 | 56) || size(&depth) != render {
            return None;
        }
        let view = held(&PENDING).view.filter(|v| v.render == render && frame.saturating_sub(v.frame) <= FRESH)?;
        let scene = unsafe { self.reflection_view(pipe, DEPTH.0, DEPTH.1, false) };
        let picture = Picture { frame, render, depth: scene.map_or(view.depth, |s| s.0.id) };
        let source = unsafe { self.reflection_view(pipe, 1, 15, true) }
            .filter(|s| s.1 == VECTORS).map(|s| Arc::downgrade(&s.0));
        let turn = held(&PENDING).begin(picture, source)?;
        let kept = pair(&r.device, &SURFACES_KEPT, render, true)?;
        let mut constants = words(render, None, KEEP_WATER, [0; 2], [0.0; 2]);
        constants[21] = turn;
        let mut inputs = [None; READS as usize];
        inputs[9] = Some((&surface.resource, sf));
        inputs[10] = Some((&depth.resource, df));
        let mut recorded = None;
        // SAFETY: both sources are visited on this list and the cache retains the destinations.
        unsafe {
            self.aside_at(&[surface.clone(), depth.clone()], &[], |list| {
                recorded = auxiliary(&r.device, &Batch::new(list), &constants, &inputs,
                    (&kept[0], SURFACE), Some((&kept[1], DXGI_FORMAT_R32_FLOAT)), [r.nothing.va; 2]);
            });
        }
        recorded?;
        let mut pending = held(&PENDING);
        pending.water.as_mut().filter(|p| p.picture == picture && p.turn == turn)?.ready = true;
        Some(())
    }

    unsafe fn capture_rays(&mut self, pipe: Pipe, hash: u64) -> Option<()> {
        let r = self.shared();
        let frame = r.space.frames();
        let scene = hash == super::super::rr_hit::RESOLVE;
        // SAFETY: the resolve has just used these entries. On water only
        // accept the prepass UAV itself, wherever the resolve reads it.
        let (picture, from, format) = if scene {
            let (depth, _) = unsafe { self.reflection_view(pipe, DEPTH.0, DEPTH.1, false) }?;
            let (from, format) = unsafe { self.reflection_view(pipe, 1, 2, false) }?;
            (Picture { frame, render: size(&depth), depth: depth.id }, from, format)
        } else {
            let (picture, source) = {
                let pending = held(&PENDING);
                let pre = pending.water.as_ref().filter(|p| p.picture.frame == frame && p.ready && p.resolved != Some(true))?;
                (pre.picture, pre.source.as_ref()?.upgrade()?)
            };
            let (from, format) = (0..16).filter_map(|i| unsafe { self.reflection_view(pipe, 1, i, false) })
                .find(|(tex, f)| Arc::ptr_eq(tex, &source) && *f == VECTORS)?;
            (picture, from, format)
        };
        if !matches!(format.0, 10 | 34 | 41 | 54) {
            return None;
        }
        let (address, len) = unsafe { self.bytes_at(pipe, 0, 129) }?;
        if len < 8 || address & 3 != 0 || !r.space.backed(address, 8) {
            return None;
        }
        let va = r.space.va(address);
        if va == 0 {
            return None;
        }
        let kept = pair(&r.device, if scene { &SCENE } else { &WET }, picture.render, false)?;
        let mut constants = words(picture.render, None, KEEP_RAYS, size(&from), [0.0; 2]);
        constants[20] = stamp(frame);
        let mut inputs = [None; READS as usize];
        inputs[4] = Some((&from.resource, format));
        let mut recorded = None;
        // SAFETY: same constant range as the title, checked above. The lease covers recording.
        unsafe {
            self.aside_at(std::slice::from_ref(&from), &[], |list| {
                recorded = auxiliary(&r.device, &Batch::new(list), &constants, &inputs,
                    (&kept[0], GRID), Some((&kept[1], METRES)), [va; 2]);
            });
        }
        recorded?;
        let mut pending = held(&PENDING);
        if scene {
            pending.scene = Some(picture);
        } else {
            pending.water.as_mut().filter(|p| p.picture == picture)?.resolved = Some(hash == RESOLVE);
        }
        Some(())
    }

    pub(super) unsafe fn capture_reflections(&mut self, pipe: Pipe, hash: u64) -> bool {
        let scene = hash == super::super::rr_hit::RESOLVE;
        if pipe != Pipe::Compute || !super::super::dlss::has_dlss() || !super::super::rr::on() || super::super::raw::goes()
            || (!scene && !water()) || (!PREPASS.contains(&hash) && !rays()) {
            return false;
        }
        let r = self.shared();
        watch(r);
        if ahead(&r.device).is_err() {
            return false;
        }
        // SAFETY: immediately behind the identified dispatch.
        unsafe {
            if PREPASS.contains(&hash) {
                self.capture_water(pipe).is_some()
            } else {
                self.capture_rays(pipe, hash).is_some()
            }
        }
    }
}

pub(super) fn water_pass(hash: u64) -> bool {
    PREPASS.contains(&hash) || matches!(hash, RESOLVE | FALLBACK)
}

impl Snapshots {
    pub(super) fn bind<'a>(&'a self, reads: &mut [Option<Seen<'a>>; READS as usize], constants: &mut [u32; WORDS]) {
        constants[20] = self.stamp;
        constants[21] = self.turn;
        if let Some(scene) = &self.scene {
            reads[4] = Some((&scene[1], METRES));
            reads[12] = Some((&scene[0], GRID));
            constants[15] |= SCENE_RAYS;
        }
        if let Some(surface) = &self.surface
            && reads[6].is_some() && constants[15] & DEPTH_INVERTED != 0
        {
            reads[9] = Some((&surface[0], SURFACE));
            reads[10] = Some((&surface[1], DXGI_FORMAT_R32_FLOAT));
            constants[15] |= WATER;
            if let Some(wet) = &self.wet {
                reads[11] = Some((&wet[1], METRES));
                reads[13] = Some((&wet[0], GRID));
                constants[15] |= WATER_RAYS;
            }
        }
    }
}

// Subtract the eyes before projection. The world coordinates can be kilometres apart from the origin.
fn relative(current: &View, old: &View) -> [[f32; 4]; 3] {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| {
        let x = if j == 3 { current.eye[k] - old.eye[k] } else { current.back[j][k] };
        old.back[i][k] * x
    }).sum()))
}

pub(super) fn record_motion<'a>(device: &ID3D12Device, batch: &Batch, found: &'a Found, mut constants: [u32; WORDS],
    mut reads: [Option<Seen<'a>>; READS as usize], guides: &'a Made5) -> Option<Arc<ID3D12Resource>> {
    let render = [constants[0], constants[1]];
    let inputs = (|| {
        let (old, scale) = found.previous?;
        let current = found.current.as_ref()?;
        let format = DXGI_FORMAT(found.vectors.view_format(0, false, 0)? as i32);
        if constants[15] & (SCENE_RAYS | WATER_RAYS) == 0 || constants[15] & DEPTH_INVERTED == 0
            || reads[6].is_none() || !matches!(format.0, 16 | 34) || found.vectors.title.samples > 1
            || found.vectors.title.depth != 1 || current.projection[3][2] <= 0.0 {
            return None;
        }
        Some((current, old, scale, format))
    })();
    // Keep the current list even on reset, water-only or missing-hit frames.
    // Only an opaque trace with usable cameras can consume pairs.
    let cameras = inputs.as_ref().filter(|_| constants[15] & SCENE_RAYS != 0).map(|(now, old, ..)| (*now, old));
    let objects = found.objects.as_ref().and_then(|input| input.advance(batch.list, cameras));
    let (current, old, scale, format) = inputs?;
    let mut cache = held(&MOVEMENT);
    let lease = match cache.acquire(|s| *s == render) {
        Some(lease) => lease,
        None => cache.install(render, texture(device, render, VECTORS).ok()?),
    };
    drop(cache);
    constants[15] |= MOTION;
    if objects.is_some() {
        constants[15] |= OBJECTS;
    }
    constants[22..24].copy_from_slice(&scale.map(f32::to_bits));
    constants[24..28].copy_from_slice(&[old.projection[0][0], old.projection[1][1], current.projection[2][2], current.projection[3][2]].map(f32::to_bits));
    for (row, dst) in relative(current, &old).iter().zip(constants[28..].chunks_exact_mut(4)) {
        dst.copy_from_slice(&row.map(f32::to_bits));
    }
    reads[0] = Some((&found.vectors.resource, format));
    reads[1] = Some((&guides[2], FORMATS[2]));
    reads[4] = Some((&guides[3], FORMATS[3]));
    auxiliary(device, batch, &constants, &reads, (&lease, VECTORS), None, objects.unwrap_or([found.nothing; 2]))?;
    Some(lease)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    #[test]
    fn two_water_views_cancel_each_other_until_the_next_frame() {
        let mut pending = Pending::default();
        let mut picture = Picture { frame: 125, depth: 7, render: [1280, 720] };
        let first = pending.begin(picture, None).unwrap();
        assert_eq!(pending.begin(picture, None), None);
        assert!(pending.water.is_none());
        assert_eq!(pending.begin(picture, None), None);
        picture.frame += 1;
        assert_ne!(pending.begin(picture, None).unwrap(), first);
    }

    #[test]
    fn water_visibility_signed_half_grid_and_virtual_motion_on_the_card() {
        let Some(gpu) = Gpu::get() else { return };
        let device = &gpu.device;
        ahead(device).unwrap();
        let size = [8, 2];
        let make = |f| texture(device, size, f).unwrap();
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, 512, D3D12_RESOURCE_FLAG_NONE);
        let input = |format, data: &[u8]| {
            let t = make(format);
            let mut row = data.to_vec();
            row.resize(256, 0);
            gpu.write_buffer(&buffer, 0, &row.repeat(2));
            gpu.copy_rows(&t, &buffer, format, size, 256, true);
            t
        };
        let floats = |data: [f32; 8]| input(DXGI_FORMAT_R32_FLOAT, &data.map(f32::to_le_bytes).concat());
        let scene = floats([0.5; 8]);
        let depths = floats([1., 0.25, 1., 0., f32::NAN, 1., 1., 1.]);
        let mut water = [[255, 15, 128, 0xc8]; 8];
        water[5][3] = 0xc0; // high bits alone are not a surface
        water[6] = [0, 0, 0, 8];
        let surface = input(SURFACE, &water.concat());
        let normal = input(SURFACE, &[[255, 0, 8, 128]; 8].concat());
        let specular = input(SURFACE, &[[128, 64, 255, 0]; 8].concat());
        let glass = input(DXGI_FORMAT_R8_UNORM, &[255, 0, 0, 255, 0, 0, 0, 0]);
        let mut motion = [[0, 0xb8, 0, 0]; 8]; // -0.5 in X on a static surface
        motion[5] = [0, 0x44, 0, 0]; // +4 on a moving surface
        let vectors = input(VECTORS, &motion.concat());
        let rays = [floats([3., 0., -3., 4., 99., 99., 99., 99.]), floats([6., 0., 5., -1., 99., 99., 99., 99.])];
        let grid = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&grid, 0, &[4f32, 1.].map(f32::to_le_bytes).concat());
        let va = unsafe { grid.GetGPUVirtualAddress() };
        let surface_copy = Arc::new([make(SURFACE), make(DXGI_FORMAT_R32_FLOAT)]);
        let [dry, wet] = [(); 2].map(|_| Arc::new([texture(device, [1, 1], GRID).unwrap(), make(METRES)]));
        let mut snapshots = Snapshots { surface: Some(surface_copy.clone()), scene: Some(dry.clone()), wet: Some(wet.clone()), turn: 2, stamp: 23 };
        let guides = FORMATS.map(make);
        let movement = make(VECTORS);
        gpu.run(|list| {
            let batch = Batch::new(list);
            let mut reads = [None; READS as usize];
            reads[9] = Some((&surface, SURFACE));
            reads[10] = Some((&depths, DXGI_FORMAT_R32_FLOAT));
            let mut capture = words(size, None, KEEP_WATER, size, [0.; 2]);
            capture[21] = snapshots.turn;
            auxiliary(device, &batch, &capture, &reads, (&surface_copy[0], SURFACE), Some((&surface_copy[1], DXGI_FORMAT_R32_FLOAT)), [va; 2]).unwrap();
            capture[15] = KEEP_RAYS;
            capture[20] = snapshots.stamp;
            for (source, result) in rays.iter().zip([&dry, &wet]) {
                reads[4] = Some((source, DXGI_FORMAT_R32_FLOAT));
                auxiliary(device, &batch, &capture, &reads, (&result[0], GRID), Some((&result[1], METRES)), [va; 2]).unwrap();
            }
        });
        let run = |snapshots: &Snapshots, objects: Option<[u64; 2]>| gpu.run(|list| {
            let batch = Batch::new(list);
            let mut reads = [None; READS as usize];
            reads[1] = Some((&normal, SURFACE));
            reads[3] = Some((&specular, SURFACE));
            reads[6] = Some((&scene, DXGI_FORMAT_R32_FLOAT));
            reads[8] = Some((&glass, DXGI_FORMAT_R8_UNORM));
            let mut w = words(size, None, HAS_DEPTH | DEPTH_INVERTED | ROUGH_IN_NORMAL, size, [1., 100.]);
            snapshots.bind(&mut reads, &mut w);
            let writes = [0, 1, 2, 3, 4].map(|i| (&guides[i], FORMATS[i]));
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Home, Is::Written)));
            held(&PASS).as_mut().unwrap().run_with(device, &batch, &w, &reads, &writes, &[va; 2], [1, 1]);
            turn_batch(list, &guides.each_ref().map(|g| (g, Is::Written, Is::Home)));
            reads[0] = Some((&vectors, VECTORS));
            reads[1] = Some(writes[2]);
            reads[4] = Some(writes[3]);
            w[15] |= MOTION;
            if objects.is_some() { w[15] |= OBJECTS; }
            for i in [4, 9, 14] { w[i] = 1f32.to_bits(); }
            w[7] = 1f32.to_bits();
            w[11] = 1f32.to_bits();
            w[22..28].copy_from_slice(&[-2f32, 1., 1., 1., 0., 1.].map(f32::to_bits));
            w[28..].copy_from_slice(&[1f32,0.,0.,0.5, 0.,1.,0.,0., 0.,0.,1.,0.].map(f32::to_bits));
            auxiliary(device, &batch, &w, &reads, (&movement, VECTORS), None, objects.unwrap_or([va; 2])).unwrap();
        });
        let read = |tex, format, stride: u64| {
            gpu.copy_rows(tex, &buffer, format, size, 256, false);
            let row = gpu.read_buffer(&buffer, 0, 8 * stride);
            row.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()
        };
        run(&snapshots, None);
        let hits = || read(&guides[3], METRES, 2);
        assert_eq!(hits(), [0x4600, 0x4200, 0x4600, 0x4200, 0x7bff, 0x7bff, 0x4400, 0x7bff]);
        let normals = read(&guides[2], FORMATS[2], 8);
        // OCT24 has no exact midpoint (2047.5). The major axis can land
        // one FP16 step below unity after normalization and UAV conversion.
        assert!((0x3bff..=0x3c00).contains(&normals[0])); // +X in the low twelve bits
        assert!(normals[3].abs_diff(0x3010) <= 1); // 8 / 63
        assert!((0x3bff..=0x3c00).contains(&normals[6])); // occluded, opaque +Z
        assert_eq!(normals[7], 0);
        let motion = read(&movement, VECTORS, 4);
        assert!((0xb000..0xb400).contains(&motion[0]), "{motion:x?}"); // water despite glass
        assert!((0xb200..0xb800).contains(&motion[2]), "{motion:x?}"); // glossy road
        assert_eq!(motion[6], 0xb800); // glass
        assert_eq!(motion[10], 0x4400); // moving object
        // Two compact records. The second moves +0.5 along X, so the
        // glossy road gets twice the camera-only motion. Water, glass,
        // a moving surface, a far hit and an out-of-range index do not.
        let make_buffer = |words: &[u32]| {
            let b = committed(device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
            gpu.write_buffer(&b, 0, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
            b
        };
        let mut records = [0; 4 + 2 * 12];
        records[0] = 2;
        records[4 + 12 + 3] = 0.5f32.to_bits();
        let pairs = make_buffer(&records);
        let mut hit_words = [[0, 1 << 17, 0x8000_0000]; 16];
        hit_words[6][1] = 2 << 17;
        let trace = make_buffer(&hit_words.concat());
        // SAFETY: both buffers live past the synchronous readback.
        let addresses = unsafe { [trace.GetGPUVirtualAddress(), pairs.GetGPUVirtualAddress()] };
        run(&snapshots, Some(addresses));
        let moved = read(&movement, VECTORS, 4);
        assert!(moved[2].abs_diff(motion[2] + 0x400) <= 2, "{moved:x?} vs {motion:x?}");
        for i in [0, 2, 3, 4, 5, 6, 7] {
            assert_eq!(moved[2 * i], motion[2 * i]);
        }
        hit_words[1][2] |= 0x2000_0000;
        gpu.write_buffer(&trace, 0, &hit_words.iter().flatten().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
        run(&snapshots, Some(addresses));
        assert_eq!(read(&movement, VECTORS, 4), motion);
        snapshots.turn = 3;
        run(&snapshots, None);
        assert_eq!(hits()[0], 0x4200);
        snapshots.stamp += 1;
        run(&snapshots, None);
        assert_eq!(hits(), [0; 8]);
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }
}
