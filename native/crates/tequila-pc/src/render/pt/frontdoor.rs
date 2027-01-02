// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
//! Title-facing entry points. Requests are committed only by Native's reset callback.
use super::{ProfileMode, config, gpu, lights, scene, switches};
use crate::render::{card, hooks, rr, upscaler};
use std::sync::{
    Mutex, OnceLock,
    atomic::{
        AtomicBool, AtomicU8, AtomicU64,
        Ordering::{AcqRel, Acquire, Relaxed, Release},
    },
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneHandle {
    pub roots: [u64; 2],
    pub near_radius: f32,
    pub(super) epoch: u64,
    pub(super) builds: [u64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Material {
    pub viewport: u32,
    pub size: [u32; 2],
    pub ids: [usize; 3],
    pub index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Refusal {
    NoContext = 0,
    NoView = 1,
    NoTarget = 2,
    GiGatesOff = 3,
    NoScene = 4,
    TlasUnready = 5,
    Format = 6,
    Surface = 7,
    Layout = 8,
    SunDir = 9,
    BounceUnwired = 10,
    Dispatch = 11,
}

const REFUSAL_COUNT: usize = 12;

// One load at each Native entry point. The high bits never authorize a dispatch.
const MODE: u8 = 3;
const AO: u8 = 4;
const GI: u8 = 8;
const PENDING: u8 = 16;
const WAITING: u8 = 32;
const DRAIN: u8 = 64;
const RUNNING: u8 = MODE | AO | GI;
#[cfg(retail_pt_hooks)]
const STARTING: u8 = 128;
#[cfg(retail_pt_hooks)]
pub(super) fn starting(on: bool) {
    if on {
        STATE.fetch_or(STARTING, Release);
    } else {
        STATE.fetch_and(!STARTING, Release);
    }
}
#[cfg(retail_pt_hooks)]
#[inline]
pub(super) fn backend_active() -> bool {
    running_state(STATE.load(Relaxed)) & (RUNNING | STARTING) != 0
}
static STATE: AtomicU8 = AtomicU8::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static EPOCH: AtomicU64 = AtomicU64::new(1);
static VIEW: OnceLock<fn() -> Option<(u32, u64)>> = OnceLock::new();
static SCENE_RESOLVER: OnceLock<fn() -> Option<SceneHandle>> = OnceLock::new();
static RESET_HOOK: OnceLock<fn()> = OnceLock::new();
static REFUSED: [AtomicU64; REFUSAL_COUNT] = [const { AtomicU64::new(0) }; REFUSAL_COUNT];
const NEED_RR: &str = "Needs DLSS with Ray Reconstruction on, and a GeForce RTX card.";
const NEED_UPSCALER: &str = "Standalone RTAO requires DLSS, FSR or XeSS.";
const NEED_RESTART: &str = "Saved. Restart the game once to turn tracing on.";
const NO_HOOKS: &str = "Not possible with this game build or a mod that changes it. The log says more.";
/// The title was to be changed for it at this start. If it is not, another start does not help.
static HOOKS_TRIED: AtomicBool = AtomicBool::new(false);

#[cfg(retail_pt_hooks)]
pub(super) fn hooks_tried() {
    HOOKS_TRIED.store(true, Release);
}
fn why_not_installed(tried: bool) -> &'static str {
    if cfg!(retail_pt_hooks) && !tried {
        NEED_RESTART
    } else {
        NO_HOOKS
    }
}
fn hooked() -> Result<(), &'static str> {
    is_installed()
        .then_some(())
        .ok_or_else(|| why_not_installed(HOOKS_TRIED.load(Acquire)))
}

#[derive(Default, Clone, Copy)]
struct Request {
    mode: u8,
    ao: bool,
    error: Option<&'static str>,
}
static REQUEST: Mutex<Request> = Mutex::new(Request {
    mode: 0,
    ao: false,
    error: None,
});
fn request() -> std::sync::MutexGuard<'static, Request> {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn install(view: fn() -> Option<(u32, u64)>) -> bool {
    VIEW.set(view).is_ok()
}
pub fn install_scene_resolver(resolve: fn() -> Option<SceneHandle>) {
    let _ = SCENE_RESOLVER.set(resolve);
}
pub fn install_reset_hook(hook: fn()) {
    let _ = RESET_HOOK.set(hook);
}
pub fn publish() {
    if INSTALLED.swap(true, AcqRel) {
        return;
    }
    let mut q = request();
    if let Ok(raw) = std::env::var("LARP_STANDALONE_RTAO") {
        q.ao = config::boot_rtao(Some(&raw));
    }
    if let Some(mode) = config::boot_override() {
        q.mode = mode as u8;
    }
    if q.mode != 0 || q.ao || switches::gi_only_asked() {
        STATE.fetch_or(PENDING, Release);
    }
}
pub fn is_installed() -> bool {
    INSTALLED.load(Acquire)
}
#[inline]
pub fn runtime_mode() -> u8 {
    STATE.load(Relaxed) & MODE
}
#[inline]
pub fn is_active() -> bool {
    runtime_mode() != 0
}
#[inline]
fn running_state(state: u8) -> u8 {
    // Preserve the request and retirement bits so fallback needs no reset.
    if state & AO != 0 && crate::render::vipt::pruning() {
        static NOTICE: OnceLock<()> = OnceLock::new();
        NOTICE.get_or_init(|| tracing::info!("VIPT: standalone_rtao held while VIPT owns indirect lighting"));
        state & !AO
    } else {
        state
    }
}

pub(crate) fn vipt_holds_rtao() -> bool {
    STATE.load(Relaxed) & AO != 0 && crate::render::vipt::pruning()
}
#[inline]
pub fn rtao_running() -> bool {
    running_state(STATE.load(Relaxed)) & AO != 0
}
#[inline]
pub fn gi_only_running() -> bool {
    STATE.load(Relaxed) & GI != 0
}
#[inline]
pub fn owns_indirect() -> bool {
    running_state(STATE.load(Relaxed)) & RUNNING != 0
}
#[inline]
pub fn switch_pending() -> bool {
    STATE.load(Relaxed) & PENDING != 0
}
#[inline]
pub(crate) fn watching() -> bool {
    STATE.load(Relaxed) != 0
}
#[inline]
pub(crate) fn retiring() -> bool {
    STATE.load(Relaxed) & (RUNNING | DRAIN) != 0
}
pub fn rtao_asked() -> bool {
    request().ao
}
pub fn gi_only_held() -> Option<&'static str> {
    if switches::gi_only_asked() && !switch_pending() && !gi_only_running() {
        last_error()
    } else {
        None
    }
}
pub fn light_tracing_asked() -> bool {
    request().mode != 0 || switches::gi_only_asked()
}
pub fn wants_targets() -> bool {
    owns_indirect()
}
pub fn wants_lighting() -> bool {
    owns_indirect()
}
pub fn reads_material() -> bool {
    is_active()
}
pub fn current_epoch() -> u64 {
    EPOCH.load(Acquire)
}
pub fn last_error() -> Option<&'static str> {
    request().error
}
pub fn suspended() -> Option<(u8, &'static str)> {
    let q = request();
    let why = held_by(q.error, rr::enabled() && rr::no_room_active());
    (q.mode != 0 && !switch_pending() && !is_active()).then_some((q.mode, why))
}
fn held_by(error: Option<&'static str>, no_room: bool) -> &'static str {
    match error.unwrap_or(NEED_RR) {
        NEED_RR if no_room => crate::render::raw::LOW_VRAM,
        why => why,
    }
}
/// Whether this card and driver have DLSS Ray Reconstruction at all.
pub fn rr_offered() -> bool {
    rr::offered_by_nvidia()
}
/// Why a profile chosen just now does not start with the next frame reset.
pub fn why_not_now() -> Option<&'static str> {
    available().err().or((!rr_offered()).then_some(NEED_RR))
}
pub fn rtao_held() -> Option<&'static str> {
    let q = request();
    if !q.ao || switch_pending() || rtao_running() {
        return None;
    }
    Some(if STATE.load(Relaxed) & AO != 0 && crate::render::vipt::pruning() {
        "Paused while VIPT is active."
    } else if owns_indirect() {
        "Paused while path tracing is active."
    } else {
        q.error.unwrap_or(NEED_UPSCALER)
    })
}
pub fn check_hardware_support() -> Result<(), &'static str> {
    if let Some(c) = card::get() {
        gpu::supported(&c.device)?;
    }
    Ok(())
}
pub fn available() -> Result<(), &'static str> {
    check_hardware_support()?;
    hooked()
}
pub fn pickable() -> Result<(), &'static str> {
    available()?;
    rr_ready().then_some(()).ok_or(NEED_RR)
}
fn rr_ready() -> bool {
    rr::on() && upscaler::who() == upscaler::Who::Dlss
}

fn change(f: impl FnOnce(&mut Request)) -> Result<(), &'static str> {
    let mut q = request();
    let old = (q.mode, q.ao);
    f(&mut q);
    if old == (q.mode, q.ao) && q.error.is_none() {
        return Ok(());
    }
    q.error = None;
    // Title patches are only safe before startup. Preserve a cold-start choice
    // for next launch without requesting a pointless in-game reset.
    if let Err(why) = hooked()
        && hooks::pt_renderer().is_some()
    {
        STATE.store(0, Release);
        if q.mode != 0 || q.ao {
            q.error = Some(why);
            return Err(why);
        }
        return Ok(());
    }
    STATE.fetch_or(PENDING, Release);
    if q.mode != 0 || q.ao {
        check_hardware_support()?;
    }
    Ok(())
}
pub fn ask_mode(mode: u8) -> Result<(), &'static str> {
    let mode = ProfileMode::from_u8(mode) as u8;
    if mode != 0 && switches::gi_only_asked() {
        switches::swap_gi_only(false);
    }
    change(|q| q.mode = mode)
}
pub fn ask_rtao(on: bool) -> Result<(), &'static str> {
    change(|q| q.ao = on)
}
pub fn ask_gi_only(on: bool) -> Result<(), &'static str> {
    if on {
        switches::gi_only_available()?;
    }
    if switches::swap_gi_only(on) != on {
        STATE.fetch_or(PENDING, Release);
    }
    if on {
        ask_mode(0)?;
    }
    Ok(())
}

fn select(
    q: Request,
    gi: bool,
    rr_active: bool,
    upscaled: bool,
    support: Result<(), &'static str>,
) -> Result<u8, &'static str> {
    if q.mode == 0 && !q.ao && !gi {
        return Ok(0);
    }
    support?;
    if q.mode != 0 {
        return rr_active.then_some(q.mode).ok_or(NEED_RR);
    }
    upscaled.then_some(if gi { GI } else { AO }).ok_or(NEED_UPSCALER)
}

pub fn on_frame_reset(rr_active: bool) {
    let previous = STATE.fetch_and(!RUNNING, AcqRel);
    reset();
    let mut q = request();
    let selected = select(
        *q,
        switches::gi_only_asked(),
        rr_active,
        upscaler::who() != upscaler::Who::Own,
        available(),
    );
    if let Err(why) = selected
        && q.error != Some(why)
    {
        tracing::warn!(why, "Native PT suspended");
    }
    q.error = selected.err();
    let drain = if previous & (RUNNING | DRAIN) != 0 { DRAIN } else { 0 };
    let held = if matches!(q.error, Some(NEED_RR | NEED_UPSCALER)) {
        WAITING
    } else {
        0
    };
    STATE.store(selected.unwrap_or(held) | drain, Release);
}

// A budget pause can end without an upscaler change. Do not repeatedly reset a
// held profile while the missing prerequisite is still absent.
#[inline]
pub(crate) fn needs_reset() -> bool {
    let state = STATE.load(Relaxed);
    if state & PENDING != 0 {
        return true;
    }
    if state & WAITING != 0 {
        return match last_error() {
            Some(NEED_RR) => rr_ready(),
            Some(NEED_UPSCALER) => upscaler::who() != upscaler::Who::Own,
            _ => false,
        };
    }
    state & MODE != 0 && !rr_ready()
}
pub(crate) fn frame(r: &crate::render::recorder::Renderer) {
    if gpu::retire(r) {
        STATE.fetch_and(!DRAIN, Release);
    }
}
pub fn reset() {
    EPOCH.fetch_add(1, AcqRel);
    clear_work();
    scene::forget_hit_scene();
    lights::forget_lights();
    super::sun::reset();
    super::plants::clear_wind_override();
    super::reuse::release_unasked();
    if let Some(reset) = RESET_HOOK.get() {
        reset();
    }
}

#[derive(Clone, Copy)]
struct Lit {
    scene: SceneHandle,
    depth: u32,
    render_id: u64,
    frame: u64,
}
static LIT: Mutex<[Option<Lit>; 2]> = Mutex::new([None; 2]);
static MATERIALS: Mutex<[Option<Material>; 2]> = Mutex::new([None; 2]);
pub fn material(m: Material) -> bool {
    if !reads_material() || m.viewport >= 2 || m.size.contains(&0) || m.ids[0] == 0 || m.index >= 2 {
        return false;
    }
    MATERIALS.lock().unwrap_or_else(|e| e.into_inner())[m.viewport as usize] = Some(m);
    true
}
pub fn wet_views(viewport: u32) -> Option<Material> {
    MATERIALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(viewport as usize)
        .copied()
        .flatten()
}
pub fn clear_work() {
    *MATERIALS.lock().unwrap_or_else(|e| e.into_inner()) = [None; 2];
    *LIT.lock().unwrap_or_else(|e| e.into_inner()) = [None; 2];
}
pub fn begin(viewport: u32) {
    if let Some(entry) = MATERIALS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(viewport as usize)
    {
        *entry = None;
    }
    if let Some(entry) = LIT.lock().unwrap_or_else(|e| e.into_inner()).get_mut(viewport as usize) {
        *entry = None;
    }
}
pub(super) fn lit(viewport: u32, render_id: u64, depth: u32, scene: SceneHandle) {
    if let Some(entry) = LIT.lock().unwrap_or_else(|e| e.into_inner()).get_mut(viewport as usize) {
        *entry = Some(Lit {
            scene,
            depth,
            render_id,
            frame: crate::render::frames::now(),
        });
    }
}
pub(super) fn guide_scene(depth: u32) -> Option<SceneHandle> {
    let view = VIEW.get().and_then(|v| v());
    let mut lit = LIT.lock().unwrap_or_else(|e| e.into_inner());
    let found = lit.iter_mut().enumerate().find(|(n, entry)| {
        entry.is_some_and(|e| {
            e.depth == depth
                && e.scene.epoch == current_epoch()
                && e.frame == crate::render::frames::now()
                && view.is_none_or(|v| v == (*n as u32, e.render_id))
        })
    });
    found.and_then(|(_, slot)| slot.take()).map(|e| e.scene)
}
pub(super) fn current_view(viewport: u32, render_id: u64) -> bool {
    viewport < 2 && VIEW.get().is_none_or(|read| read() == Some((viewport, render_id)))
}
pub(super) fn resolve_current() -> Option<SceneHandle> {
    SCENE_RESOLVER.get()?()
}
pub fn resolve_scene(handles: [u64; 2], roots: [u64; 2], near_radius: f32) -> Option<SceneHandle> {
    if !near_radius.is_finite()
        || near_radius <= 0.
        || roots.contains(&0)
        || roots[0] == roots[1]
        || handles[0] == handles[1]
    {
        return None;
    }
    let r = hooks::pt_renderer()?;
    let mut builds = [0; 2];
    for (i, root) in roots.into_iter().enumerate() {
        if hooks::pt_structure(handles[i])? != root {
            return None;
        }
        builds[i] = r.pt_structure(root)?.1;
    }
    Some(SceneHandle {
        roots,
        near_radius,
        epoch: current_epoch(),
        builds,
    })
}

pub fn record_refusal(reason: Refusal) {
    if REFUSED[reason as usize].fetch_add(1, Relaxed) == 0 {
        tracing::warn!(?reason, "Native PT kept the original pass");
    }
}
pub fn lighting_refused() {
    record_refusal(Refusal::NoTarget);
}
pub fn report_exit() {
    for (index, count) in REFUSED.iter().enumerate() {
        let n = count.load(Relaxed);
        if n != 0 {
            tracing::info!(index, n, "PT refusals");
        }
    }
    super::plants::report();
    lights::report_lights_exit();
    scene::report_hit_probe_exit();
    super::probe_timing::report_exit();
}

pub(super) fn indirect_owner() -> Option<config::Owner> {
    match running_state(STATE.load(Relaxed)) & RUNNING {
        mode @ (1 | 2) => Some(config::Owner::PathTracing(mode)),
        GI => Some(config::Owner::GiOnly),
        AO => Some(config::Owner::Rtao),
        _ => None,
    }
}
pub fn lighting_enabled(render_id: u64) -> [bool; 2] {
    lighting_policy(render_id, None)
}
pub fn lighting_policy(_render_id: u64, light: Option<KeyLight>) -> [bool; 2] {
    let Some(owner) = indirect_owner() else {
        return [false; 2];
    };
    let p = config::current(crate::render::frames::now(), owner);
    [p.enable_gi, p.enable_sun && !skips_sun(&p, light)]
}
pub struct Light {
    pub viewport: u32,
    pub render_id: u64,
    pub size: [u32; 2],
    pub ids: [usize; 4],
    pub handles: [u64; 2],
    pub scene: Option<SceneHandle>,
    pub camera: super::Camera,
    pub jitter: [f32; 2],
    pub sun: Option<[f32; 3]>,
    pub sun_radiance: Option<[f32; 3]>,
    pub exposure: Option<super::LiveExposure>,
    pub hit_scene: Option<super::PinnedHitScene>,
    pub is_sun: bool,
}

pub struct LightFallback {
    pub size: [u32; 2],
    pub ids: [usize; 4],
    pub handles: [u64; 2],
    pub scene: Option<SceneHandle>,
    pub is_sun: bool,
}

/// The directional light of the frame, its direction toward the light with z up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyLight {
    pub direction: [f32; 3],
    pub radiance: [f32; 3],
    pub is_sun: bool,
}

impl KeyLight {
    const DARKEST: f32 = 1e-4;

    pub(super) fn is_dark(&self) -> bool {
        !self.is_sun || self.direction[2] <= 0.0 || self.radiance.iter().all(|&v| v <= Self::DARKEST)
    }
}

pub(super) fn skips_sun(params: &config::Params, light: Option<KeyLight>) -> bool {
    params.enable_sun && params.sun_override == config::Override::None && light.is_some_and(|light| light.is_dark())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn off_stays_dormant_and_lite_full_require_rr_and_dxr() {
        let mut q = Request::default();
        assert_eq!(select(q, false, false, false, Err("no card")), Ok(0));
        for mode in [1, 2] {
            q.mode = mode;
            assert_eq!(select(q, false, false, true, Ok(())), Err(NEED_RR));
            assert_eq!(select(q, false, true, true, Err("no DXR")), Err("no DXR"));
            assert_eq!(select(q, false, true, true, Ok(())), Ok(mode));
        }
        q.ao = true;
        assert_eq!(select(q, false, true, true, Ok(())), Ok(2));
        q.mode = 0;
        assert_eq!(select(q, false, false, true, Ok(())), Ok(AO));
        assert_eq!(select(q, false, false, false, Ok(())), Err(NEED_UPSCALER));
    }

    #[test]
    fn a_held_profile_says_what_the_player_can_do() {
        assert_eq!(why_not_installed(false), if cfg!(retail_pt_hooks) { NEED_RESTART } else { NO_HOOKS });
        // Refused at this start: the next one would be refused too.
        assert_eq!(why_not_installed(true), NO_HOOKS);
        assert_eq!(held_by(None, false), NEED_RR);
        assert_eq!(held_by(Some(NEED_RR), true), crate::render::raw::LOW_VRAM);
        assert_eq!(held_by(Some(NEED_RESTART), true), NEED_RESTART);
    }
}
