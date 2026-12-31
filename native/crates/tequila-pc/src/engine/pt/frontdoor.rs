//! Title view lifetime, material dispatch and lighting binds. The bind runs
//! before the write. Transitions must follow that bind even if the write fails.
//! Adapted from larp-more-better v0.9.0, GPL-3.0-or-later

use super::{
    Camera, Frame, KeyLight, LightingFrame, LiveExposure, MaterialFrame, PtWorkMode, TargetIds,
    call, global, lights, probe_resolve, read, runtime, scene_hook, sites::*,
};
use std::sync::{
    Mutex,
    atomic::{
        AtomicU64, AtomicUsize,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
    },
};

pub(super) const READ: u16 = 0x103;
pub(super) const WRITE: u16 = 0x105;
const FORMATS: [u8; 2] = [10, 61];
static TARGETS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static NEXT_RENDER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    pub viewport: usize,
    pub serial: u64,
    pub jitter: [f32; 2],
    pub epoch: u64,
}

#[derive(Default)]
struct Viewport {
    sample: Option<Sample>,
    pending: Option<(usize, MaterialFrame)>,
    captured: u64,
}

static VIEWS: Mutex<[Viewport; 2]> = Mutex::new(
    [const {
        Viewport {
            sample: None,
            pending: None,
            captured: 0,
        }
    }; 2],
);

fn views() -> std::sync::MutexGuard<'static, [Viewport; 2]> {
    VIEWS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) struct Gate {
    // A backend reset can occur between a good write and the next bind
    // without recreating the title targets. Zero denotes no usable epoch.
    written_epoch: AtomicU64,
    bound: AtomicU64,
}

impl Gate {
    pub const fn new() -> Self {
        Self {
            written_epoch: AtomicU64::new(0),
            bound: AtomicU64::new(0),
        }
    }

    pub fn clear(&self) {
        self.wrote(None);
        self.bound.store(0, Release);
    }

    pub fn wrote(&self, epoch: Option<u64>) {
        self.written_epoch
            .store(epoch.map_or(0, |e| e.wrapping_add(1)), Release);
    }

    pub fn latch(&self, serial: u64, epoch: u64) -> bool {
        if serial == 0 || self.written_epoch.load(Acquire).checked_sub(1) != Some(epoch) {
            return false;
        }
        self.bound.store(serial, Release);
        true
    }

    pub fn latched(&self, serial: u64) -> bool {
        serial != 0 && self.bound.load(Acquire) == serial
    }
}

static GATES: [Gate; 2] = [const { Gate::new() }; 2];

fn reset_state() {
    *views() = Default::default();
    GATES.iter().for_each(Gate::clear);
    probe_resolve::reset();
    lights::reset();
}

// Native maps title TLS via the engine's thread_block. All subsequent reads
// and calls are confined to the title phase that owns the objects.
pub(super) fn slot() -> Option<usize> {
    let tls = super::super::thread_block();
    if tls == 0 {
        return None;
    }
    unsafe {
        let rva = if read::<u32>(tls + 0x12d8) & 0x26 != 0 {
            RENDERED
        } else {
            RECORDED
        };
        let i = read::<u32>(runtime().base + rva);
        (i < 2).then_some(i as usize)
    }
}

pub(super) fn context() -> Option<usize> {
    let tls = super::super::thread_block();
    if tls == 0 {
        return None;
    }
    unsafe {
        let ctx = read::<usize>(tls + 0x12a8);
        (ctx != 0 && read::<u8>(ctx + 0x1220c) == 1).then_some(ctx)
    }
}

pub(super) fn layer_zero() -> bool {
    let tls = super::super::thread_block();
    tls != 0 && unsafe { read::<u32>(tls + 0x9a0) == 0 }
}

pub(super) fn sample() -> Option<Sample> {
    let s = views()[slot()?].sample?;
    (s.epoch == runtime().backend.current_epoch()).then_some(s)
}

// Observe the original upscaler's final jitter call, after it has written
// both pixel offsets. The title receives [2*x, -2*y], PT receives [-x, -y].
pub(super) unsafe extern "system" fn jitter(object: usize, clip: *const [f32; 2]) {
    let rt = runtime();
    unsafe {
        if rt.backend.is_active() {
            let i = read::<u32>(rt.base + RECORDED) as usize;
            if i < 2 {
                let inverted = read::<u8>(object + 0x147) != 0;
                let jitter = [0x118, 0x120].map(|off| -read::<f32>(object + off + 4 * i));
                let sample = (inverted && jitter.iter().all(|v| v.is_finite())).then(|| Sample {
                    viewport: i,
                    serial: NEXT_RENDER.fetch_add(1, Relaxed),
                    jitter,
                    epoch: rt.backend.current_epoch(),
                });
                views()[i] = Viewport {
                    sample,
                    ..Default::default()
                };
            }
        }
        let original: unsafe extern "system" fn(usize, *const [f32; 2]) =
            std::mem::transmute(rt.base + CLIP_JITTER);
        original(object, clip);
    }
}

pub(super) unsafe fn enabled() -> bool {
    let base = runtime().base;
    unsafe { read::<u8>(base + GI_ENABLED) == 1 && read::<u8>(base + GI_VALID) == 1 }
}

pub(super) unsafe fn parity(rva: usize) -> Option<usize> {
    let i = unsafe { read::<u32>(runtime().base + rva) };
    (i < 2).then_some(i as usize)
}

pub(super) unsafe fn backing(view: usize) -> usize {
    if view == 0 {
        0
    } else {
        unsafe { read(view + 8) }
    }
}

pub(super) unsafe fn resource(view: usize) -> usize {
    let texture = unsafe { backing(view) };
    if texture == 0 {
        0
    } else {
        unsafe { read(texture + 0x20) }
    }
}

pub(super) unsafe fn srv(target: usize) -> Option<usize> {
    unsafe {
        let tex = backing(target);
        if tex == 0 {
            return None;
        }
        let view = read::<usize>(tex + 0x28);
        (backing(view) == tex).then_some(view)
    }
}

pub(super) unsafe fn extent(view: usize, target: bool) -> Option<[u32; 2]> {
    unsafe {
        let tex = backing(view);
        if tex == 0 {
            return None;
        }
        let mip = if target {
            (read::<u8>(view + 0x12) >> 1) & 15
        } else if read::<u16>(view + 0x16) >= 0xf000 {
            0
        } else {
            read::<u8>(view + 0x12) & 15
        };
        let size = [0x38, 0x3a].map(|off| u32::from(read::<u16>(tex + off)) >> mip);
        (!size.contains(&0)).then_some(size)
    }
}

unsafe fn tracked(tex: usize) -> bool {
    tex != 0
        && unsafe {
            read::<u16>(tex + 0x12).wrapping_sub(1) < read::<u16>(runtime().base + TRACKED)
        }
}

pub(super) unsafe fn usable(view: usize) -> bool {
    unsafe { tracked(backing(view)) && resource(view) != 0 }
}

// SRV/UAV ranges start at +0x12, target ranges at +0x18. A bare resource
// transitions the entire texture. Only the first six bytes of a range are live.
pub(super) unsafe fn transition_range(ctx: usize, tex: usize, range_at: Option<usize>, usage: u16) {
    unsafe {
        if !tracked(tex) {
            return;
        }
        let mut range = [u32::MAX, 0xffff];
        if let Some(at) = range_at {
            std::ptr::copy_nonoverlapping(at as *const u8, range.as_mut_ptr().cast(), 6);
        }
        ((ctx + 0x121a4) as *mut u8).write(1);
        let change: unsafe extern "system" fn(usize, u8, usize, *const u32, u16) =
            std::mem::transmute(runtime().base + TRANSITION);
        change(ctx, 0, tex, range.as_ptr(), usage);
    }
}

pub(super) unsafe fn transition(ctx: usize, view: usize, usage: u16) {
    unsafe { transition_range(ctx, backing(view), Some(view + 0x12), usage) }
}

pub(super) unsafe fn open(ctx: usize) -> Option<usize> {
    let base = runtime().base;
    unsafe {
        let flush: unsafe extern "system" fn(usize) = std::mem::transmute(base + FLUSH);
        let take: unsafe extern "system" fn(usize) -> u64 = std::mem::transmute(base + TAKE_LIST);
        flush(ctx + 0x12780);
        if read::<usize>(ctx + 0x127c8) == 0 {
            take(ctx + 0x12780);
        }
        let command = read::<usize>(ctx + 0x127c8);
        (command != 0).then_some(command)
    }
}

pub(super) fn key_light_of(
    direction: [f32; 3],
    sun: [f32; 3],
    strength: f32,
    tint: [f32; 3],
) -> Option<KeyLight> {
    let dot = |a: [f32; 3], b: [f32; 3]| a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let length = dot(direction, direction);
    let radiance = tint.map(|v| v * strength);
    if !(0.98..1.02).contains(&length) || !radiance.iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(KeyLight {
        direction,
        radiance,
        is_sun: dot(direction, sun) > 0.9999 * (length * dot(sun, sun)).sqrt(),
    })
}

pub(super) unsafe fn key_light() -> Option<KeyLight> {
    let base = runtime().base;
    unsafe {
        key_light_of(
            read(base + DIRECTION),
            read(base + SUN),
            read(base + STRENGTH),
            read(base + TINT),
        )
    }
}

pub(super) unsafe fn exposure(buffer: usize) -> Option<(usize, LiveExposure)> {
    if buffer == 0 {
        return None;
    }
    unsafe {
        let bytes =
            u64::from(read::<u32>(buffer + 8)) * u64::from(read::<u16>(buffer + 0xc) & 0xfff);
        let view = read::<usize>(buffer + 0x28);
        if bytes == 0 || backing(view) != buffer {
            return None;
        }
        let view_handle = read(view + 0x18);
        (view_handle != 0).then_some((view, LiveExposure { view_handle, bytes }))
    }
}

pub(super) unsafe fn frame(
    s: Sample,
    size: [u32; 2],
    key: Option<KeyLight>,
    hits: bool,
    live: bool,
) -> (Frame, usize) {
    let base = runtime().base;
    let at = base + VIEWPORTS + VIEWPORT_STRIDE * s.viewport;
    unsafe {
        let [near, far, fov_degrees, aspect] = read::<[f32; 4]>(at + 0x6d0);
        let camera = Camera {
            matrix: read(at + 0xc0),
            near,
            far,
            fov_degrees,
            aspect,
        };
        let scene = scene_hook::current();
        let hit = if hits {
            scene.and_then(|scene| scene_hook::hit_scene(scene))
        } else {
            None
        };
        let exposure = if live {
            let get: unsafe extern "system" fn() -> usize = std::mem::transmute(base + EXPOSURE);
            exposure(get()).filter(|(v, _)| tracked(backing(*v)))
        } else {
            None
        };
        (
            Frame {
                viewport: s.viewport as u32,
                render_id: s.serial,
                jitter: s.jitter,
                size,
                camera,
                key,
                scene,
                hit,
                exposure: exposure.map(|(_, e)| e),
            },
            exposure.map_or(0, |(v, _)| v),
        )
    }
}

pub(super) fn target_ids(
    probes: bool,
    mut id: impl FnMut(usize) -> usize,
    outputs: [usize; 2],
) -> TargetIds {
    TargetIds {
        guides: [ALBEDO, NORMAL, GUIDE].map(&mut id),
        wet: [DEPTH, COAT, COAT + 8, FLAGS].map(&mut id),
        lit: [DIFFUSE, DIFFUSE + 8, SUN_TEXTURE].map(&mut id),
        outputs,
        history: if probes {
            probe_resolve::HISTORY_TARGETS.map(id)
        } else {
            [0; 13]
        },
    }
}

unsafe fn release(i: usize) {
    let target = TARGETS[i].swap(0, AcqRel);
    if target != 0 {
        let drop_target: unsafe extern "system" fn(usize) =
            unsafe { std::mem::transmute(runtime().base + RELEASE_TARGET) };
        unsafe { drop_target(target) };
    }
}

pub(super) unsafe extern "system" fn create(arg: usize) {
    let rt = runtime();
    unsafe {
        let original: unsafe extern "system" fn(usize) =
            std::mem::transmute(rt.base + CREATE_GUIDES);
        original(arg);
        if !rt.backend.is_active() {
            return;
        }
        reset_state();
        let mode = rt.backend.work_mode();
        let Some(size) = extent(global(NORMAL), true) else {
            tracing::warn!("PT: no guide extent, retaining stock lighting");
            return;
        };
        let init: unsafe extern "system" fn(*mut u8, u8, u16, u16, u8, u8, u8, u16, u8) =
            std::mem::transmute(rt.base + INIT_DESC);
        let create: unsafe extern "system" fn(
            u64,
            *const u64,
            usize,
            *const u8,
            *const [u32; 4],
            usize,
            u32,
            *mut [u32; 4],
        ) -> usize = std::mem::transmute(rt.base + CREATE_TARGET);
        for (i, format) in FORMATS.into_iter().enumerate() {
            if !mode.lighting[i] {
                release(i);
                continue;
            }
            let mut desc = [0u8; 16];
            init(
                desc.as_mut_ptr(),
                format,
                size[0] as u16,
                size[1] as u16,
                1,
                0,
                0xff,
                1,
                1,
            );
            let old = TARGETS[i].load(Acquire);
            let new = create(0, &0, old, desc.as_ptr(), &[0; 4], 0, 0x88, &mut [0; 4]);
            TARGETS[i].store(new, Release);
            if new == 0 {
                tracing::warn!(i, "PT: title target creation failed");
            }
        }
        let outputs = TARGETS.each_ref().map(|t| resource(t.load(Acquire)));
        rt.backend.targets(
            size,
            target_ids(mode.retire_probes, |rva| resource(global(rva)), outputs),
        );
    }
}

pub(super) unsafe extern "system" fn destroy() {
    reset_state();
    unsafe {
        release(0);
        release(1);
        runtime().backend.reset();
        call(DESTROY_GUIDES);
    }
}

unsafe fn snapshot(s: Sample) -> Option<(MaterialFrame, [usize; 2])> {
    unsafe {
        let index = parity(SPEC_PARITY)?;
        let [depth, coat, flags] = [DEPTH, COAT + 8 * index, FLAGS].map(|rva| global(rva));
        let size = extent(depth, true)?;
        let targets = [depth, coat, flags];
        let ids = targets.map(|t| resource(t));
        if ids.contains(&0)
            || targets
                .iter()
                .any(|&t| extent(t, true) != Some(size) || (read::<u8>(t + 0x12) >> 1) & 15 != 0)
            || read::<u8>(coat + 0x13) != 87
            || !matches!(read::<u8>(flags + 0x13), 118 | 20)
            || !usable(coat)
            || !usable(flags)
        {
            return None;
        }
        let srvs = [srv(coat)?, global(FLAGS_SRV)];
        for (v, id) in [
            (global(COAT_VIEW + 8 * index), ids[1]),
            (srvs[0], ids[1]),
            (global(FLAGS_VIEW), ids[2]),
            (srvs[1], ids[2]),
        ] {
            if resource(v) != id || extent(v, false) != Some(size) {
                return None;
            }
        }
        let handles = srvs.map(|v| read::<u64>(v + 0x18));
        if handles.contains(&0) {
            return None;
        }
        Some((
            MaterialFrame {
                viewport: s.viewport as u32,
                render_id: s.serial,
                size,
                ids,
                handles,
                index: index as u32,
            },
            srvs,
        ))
    }
}

unsafe fn before_masks(ctx: usize, groups: [u32; 3]) -> Option<MaterialFrame> {
    let backend = runtime().backend;
    if !backend.is_active() || !backend.work_mode().materials {
        return None;
    }
    let i = slot()?;
    views()[i].pending = None;
    if context()? != ctx {
        return None;
    }
    backend.begin(i as u32);
    let s = sample()?;
    unsafe {
        let (m, _) = snapshot(s)?;
        let [x, y] = m.size.map(|n| n.div_ceil(8));
        if groups != [x, y, 1] || !backend.before_masks(open(ctx)?, &m) {
            return None;
        }
        Some(m)
    }
}

pub(super) unsafe extern "system" fn masks(ctx: usize, x: u32, y: u32, z: u32) {
    unsafe {
        let pending = before_masks(ctx, [x, y, z]);
        let original: unsafe extern "system" fn(usize, u32, u32, u32) =
            std::mem::transmute(runtime().base + DISPATCH);
        original(ctx, x, y, z);
        if let Some(m) = pending
            && let Some(command) = open(ctx)
        {
            runtime().backend.after_masks(command, &m);
            views()[m.viewport as usize].pending = Some((ctx, m));
        }
    }
}

pub(super) unsafe extern "system" fn mask_pass() {
    unsafe { call(MASK_PASS) };
    let backend = runtime().backend;
    if !backend.is_active() || !backend.work_mode().materials {
        return;
    }
    let Some(s) = sample() else {
        return;
    };
    let Some((ctx, m)) = views()[s.viewport].pending.take() else {
        return;
    };
    if context() != Some(ctx) || m.render_id != s.serial || views()[s.viewport].captured == s.serial
    {
        return;
    }
    unsafe {
        let Some((current, srvs)) = snapshot(s) else {
            return;
        };
        if current != m {
            return;
        }
        for v in srvs {
            transition(ctx, v, READ);
        }
        if let Some(command) = open(ctx)
            && backend.material(command, &m)
        {
            views()[s.viewport].captured = s.serial;
        }
    }
}

pub(super) unsafe fn depth_only() {
    let backend = runtime().backend;
    if !backend.work_mode().materials || !unsafe { enabled() } {
        return;
    }
    let Some(s) = sample() else {
        return;
    };
    if views()[s.viewport].captured == s.serial {
        return;
    }
    unsafe {
        let depth = global(DEPTH);
        if let Some(size) = extent(depth, true)
            && resource(depth) != 0
        {
            backend.material(
                0,
                &MaterialFrame {
                    viewport: s.viewport as u32,
                    render_id: s.serial,
                    size,
                    ids: [resource(depth), 0, 0],
                    handles: [0; 2],
                    index: 0,
                },
            );
        }
    }
}

unsafe fn stock_view(i: usize) -> Option<usize> {
    unsafe {
        if i == 1 {
            return srv(global(SUN_TEXTURE));
        }
        if !enabled() {
            return None;
        }
        let offset = 8 * (1 - parity(PARITY)?);
        let view = global(DIFFUSE_SRV + offset);
        let tex = backing(view);
        (tex != 0 && tex == backing(global(DIFFUSE + offset))).then_some(view)
    }
}

unsafe fn selected(i: usize, bind: bool) -> Option<usize> {
    let backend = runtime().backend;
    if !backend.is_active() {
        return None;
    }
    let s = sample()?;
    let target = TARGETS[i].load(Acquire);
    unsafe {
        srv(target)?;
        if bind {
            if !backend.work_mode().lighting[i] || !usable(stock_view(i)?) {
                return None;
            }
            GATES[i].latch(s.serial, s.epoch).then_some(target)
        } else {
            GATES[i].latched(s.serial).then_some(target)
        }
    }
}

unsafe fn indirect(bind: bool) -> usize {
    unsafe {
        let original: unsafe extern "system" fn() -> usize =
            std::mem::transmute(runtime().base + INDIRECT_VIEW);
        let stock = original();
        selected(0, bind).and_then(|t| srv(t)).unwrap_or(stock)
    }
}

pub(super) unsafe extern "system" fn indirect_view() -> usize {
    unsafe { indirect(true) }
}
pub(super) unsafe extern "system" fn indirect_transition() -> usize {
    unsafe { indirect(false) }
}

pub(super) unsafe extern "system" fn sun_bind() {
    unsafe {
        if let Some(target) = selected(1, true) {
            let bind: unsafe extern "system" fn(u32, usize) =
                std::mem::transmute(runtime().base + BIND_TEXTURE);
            bind(
                u32::from(read::<u16>(runtime().base + SUN_KEY)),
                backing(target),
            );
        } else {
            call(SUN_BIND);
        }
    }
}

pub(super) unsafe extern "system" fn sun_target() -> usize {
    unsafe {
        let original: unsafe extern "system" fn() -> usize =
            std::mem::transmute(runtime().base + SUN_TARGET);
        selected(1, false).unwrap_or_else(|| original())
    }
}

unsafe fn write_light(
    ctx: usize,
    frame: Frame,
    exposure_view: usize,
    i: usize,
    trace: bool,
) -> bool {
    let backend = runtime().backend;
    unsafe {
        let Some(old) = stock_view(i) else {
            return false;
        };
        let output = TARGETS[i].load(Acquire);
        let [Some(d), Some(n), Some(result)] =
            [global(DEPTH), global(NORMAL), output].map(|t| srv(t))
        else {
            return false;
        };
        let views = [d, n, old, result];
        if views.iter().any(|&v| !usable(v)) || extent(output, true) != Some(frame.size) {
            return false;
        }
        let input = LightingFrame {
            frame,
            ids: views.map(|v| resource(v)),
            handles: [old, result].map(|v| read(v + 0x18)),
            is_sun: i == 1,
        };
        for view in views {
            transition(ctx, view, READ);
        }
        if i == 0 && exposure_view != 0 {
            transition(ctx, exposure_view, READ);
        }
        let Some(command) = open(ctx) else {
            return false;
        };
        (trace && backend.lighting(command, &input)) || backend.lighting_fallback(command, &input)
    }
}

pub(super) fn light_frame<S: Copy>(
    gates: &[Gate; 2],
    serial: u64,
    epoch: u64,
    wanted: [bool; 2],
    resolve: impl FnOnce() -> Option<S>,
    mut write: impl FnMut(S, usize, bool) -> bool,
) {
    let bound = gates.each_ref().map(|g| g.latched(serial));
    let scene = if wanted.contains(&true) || bound.contains(&true) {
        resolve()
    } else {
        None
    };
    for i in 0..2 {
        let wrote = (wanted[i] || bound[i]) && scene.is_some_and(|s| write(s, i, wanted[i]));
        gates[i].wrote((wanted[i] && wrote).then_some(epoch));
        if bound[i] && !wrote {
            tracing::warn!(
                serial,
                lane = i,
                "PT: could not fill a bound lighting target"
            );
        }
    }
}

unsafe fn light(s: Sample, mode: PtWorkMode) {
    let backend = runtime().backend;
    let key = unsafe { key_light() };
    let policy = backend.lighting_policy(s.serial, key);
    let wanted = [0, 1].map(|i| mode.lighting[i] && policy[i]);
    unsafe {
        light_frame(
            &GATES,
            s.serial,
            s.epoch,
            wanted,
            || {
                let ctx = context()?;
                let size = extent(global(DEPTH), true)?;
                let (frame, exposure) = frame(
                    s,
                    size,
                    key,
                    mode.hit_records,
                    wanted[0] && mode.real_bounce,
                );
                Some((ctx, frame, exposure))
            },
            |(ctx, frame, exposure), i, trace| write_light(ctx, frame, exposure, i, trace),
        );
    }
    backend.cancel_reuse(s.viewport as u32);
}

pub(super) unsafe extern "system" fn lighting() {
    let backend = runtime().backend;
    if backend.is_active() {
        if layer_zero()
            && let Some(s) = sample()
        {
            unsafe { light(s, backend.work_mode()) };
        } else {
            GATES.iter().for_each(|g| g.wrote(None));
        }
    }
    unsafe { call(LIGHTING) };
}
