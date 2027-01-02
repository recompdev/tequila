//! AMD FSR Ray Regeneration: the FidelityFX denoiser
//! (`amd_fidelityfx_denoiser_dx12.dll`, FSR SDK 2.4.0, Ray Regeneration
//! 1.2.1), the AMD counterpart of DLSS Ray Reconstruction ([`crate::rr`]).
//!
//! Asked for by `LARP_RAYREGEN=1`. The library sits beside the FidelityFX
//! loader in `LARP_FSR_PATH` and is reached through the same five calls
//! ([`crate::ffx`]); its descriptions are those of the SDK's
//! `denoisers/include/ffx_denoiser.h`.
//!
//! It runs on RDNA 4 (Radeon RX 9000) and later only: every one of its
//! programs is built on FP8 matrix instructions (`wmma_fp8`), which earlier
//! cards do not have. On other devices the loader does not list it (seen on
//! an RX 7900 XTX: no versions, and a context's creation answers "no
//! provider"), and the library itself refuses them ("Device is not
//! supported for provider."). [`prepare`] makes one small context to learn
//! whether this device is one it runs on, and destroys it.
//!
//! Unlike DLSS Ray Reconstruction it neither upscales nor takes the
//! composed colour: it denoises each lighting signal (here: the title's
//! opaque ray-traced reflections, `SIGNAL_INDIRECT_SPECULAR`) at half or render
//! resolution (`LARP_RAYREGEN_SCALE`, default `half`), after [`crate::rr::raw`]
//! extracts them and before the title composes them.
//!
//! Current v1 constraints:
//! - Motion vectors in `rayregen_prep.hlsl` are camera-reprojection-only
//!   (dynamic object motion vectors are not yet plumbed).
//! - When `LARP_UPSCALER=off`, no FidelityFX context or frame-reset hook is
//!   installed, so jitter stays `[0, 0]`, inverted depth is assumed, and
//!   frame resets are not observed.
//! - Repack guards both `gate == 0` and stale ray-word frame stamps on the
//!   GPU (matching `rr/raw_energy.hlsl`), while the CPU still records
//!   `ffxDispatch` because those words are not read back to the CPU.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::barriers;
use crate::ffx::{self, Header};
use crate::host::HostList;

/// Description types (`ffx_denoiser.h`: `FFX_API_EFFECT_ID_DENOISER` is
/// `0x0005_0000`, its sub ids are `FFX_API_MAKE_EFFECT_SUB_ID`).
pub const CREATE_DENOISER: u64 = 0x0005_0001;
pub const DISPATCH_DENOISER: u64 = 0x0005_0041;
pub const DISPATCH_INDIRECT_SPECULAR: u64 = 0x0005_0048;
pub const QUERY_DENOISER_GPU_MEMORY: u64 = 0x0005_0082;

/// `FFX_DENOISER_VERSION`: the header version the descriptions' layout is
/// from, `(major << 22) | (minor << 12) | patch`, 1.2.1.
pub const VERSION: u32 = (1 << 22) | (2 << 12) | 1;

/// `FfxApiDenoiserSignalFlags`.
pub const SIGNAL_INDIRECT_SPECULAR: u32 = 1 << 5;

/// `FfxApiDispatchDenoiserFlags`.
const DISPATCH_RESET: u32 = 1 << 0;
const DISPATCH_NON_ENCODED_ALBEDO: u32 = 1 << 1;

/// `ffxCreateContextDescDenoiser`.
#[repr(C)]
struct CreateDenoiser {
    header: Header,
    version: u32,
    max_render: [u32; 2],
    signal_flags: u32,
    checkerboard_signal_flags: u32,
    flags: u32,
}

/// `FfxApiDenoiserSignal`.
#[repr(C)]
struct DenoiserSignal {
    input: ffx::Resource,
    output: ffx::Resource,
    checkerboard_origin: u32,
}

/// `ffxDispatchDescDenoiser`.
#[repr(C)]
struct DispatchDenoiser {
    header: Header,
    command_list: *mut c_void,
    linear_depth: ffx::Resource,
    motion_vectors: ffx::Resource,
    normals: ffx::Resource,
    specular_albedo: ffx::Resource,
    diffuse_albedo: ffx::Resource,
    motion_vector_scale: [f32; 3],
    jitter_offsets: [f32; 2],
    camera_position_delta: [f32; 3],
    view: [[f32; 4]; 4],
    projection: [[f32; 4]; 4],
    linear_depth_bounds: [f32; 2],
    render_size: [u32; 2],
    frame_index: u32,
    flags: u32,
}

/// `ffxDispatchDescDenoiserIndirectSpecular`.
#[repr(C)]
struct DispatchIndirectSpecular {
    header: Header,
    signal: DenoiserSignal,
}

/// `FfxApiEffectMemoryUsage`.
#[repr(C)]
#[derive(Default)]
struct MemoryUsage {
    total: u64,
    _aliasable: u64,
}

/// `ffxQueryDescDenoiserGetGPUMemoryUsage`.
#[repr(C)]
struct QueryGpuMemory {
    header: Header,
    device: *mut c_void,
    max_render: [u32; 2],
    signal_flags: u32,
    checkerboard_signal_flags: u32,
    flags: u32,
    usage: *mut MemoryUsage,
}

/// Constant buffer layout matching `PrepConstants` in `rayregen_prep.hlsl`.
#[repr(C)]
#[derive(Clone, Copy)]
struct PrepConstants {
    width: u32,
    height: u32,
    flags: u32,
    sky_depth: f32,
    inv_sx: f32,
    inv_sy: f32,
    proj_a: f32,
    proj_b: f32,
    prev_sx: f32,
    prev_sy: f32,
    near_z: f32,
    far_z: f32,
    c2p: [[f32; 4]; 4],
    cam_right: [f32; 3],
    cam_scale_x: f32,
    cam_up: [f32; 3],
    cam_scale_y: f32,
    cam_back: [f32; 3],
    nov_default: f32,
    out_width: u32,
    out_height: u32,
    scale_shift: u32,
    pad0: u32,
}

const _: () = {
    assert!(std::mem::size_of::<CreateDenoiser>() == 40);
    assert!(std::mem::offset_of!(CreateDenoiser, max_render) == 20);
    assert!(std::mem::offset_of!(CreateDenoiser, flags) == 36);
    assert!(std::mem::size_of::<DenoiserSignal>() == 0x68);
    assert!(std::mem::size_of::<DispatchIndirectSpecular>() == 0x78);
    assert!(std::mem::offset_of!(DispatchDenoiser, command_list) == 0x10);
    assert!(std::mem::offset_of!(DispatchDenoiser, linear_depth) == 0x18);
    assert!(std::mem::offset_of!(DispatchDenoiser, motion_vectors) == 0x48);
    assert!(std::mem::offset_of!(DispatchDenoiser, normals) == 0x78);
    assert!(std::mem::offset_of!(DispatchDenoiser, specular_albedo) == 0xA8);
    assert!(std::mem::offset_of!(DispatchDenoiser, diffuse_albedo) == 0xD8);
    assert!(std::mem::offset_of!(DispatchDenoiser, motion_vector_scale) == 0x108);
    assert!(std::mem::offset_of!(DispatchDenoiser, jitter_offsets) == 0x114);
    assert!(std::mem::offset_of!(DispatchDenoiser, camera_position_delta) == 0x11C);
    assert!(std::mem::offset_of!(DispatchDenoiser, view) == 0x128);
    assert!(std::mem::offset_of!(DispatchDenoiser, projection) == 0x168);
    assert!(std::mem::offset_of!(DispatchDenoiser, linear_depth_bounds) == 0x1A8);
    assert!(std::mem::offset_of!(DispatchDenoiser, render_size) == 0x1B0);
    assert!(std::mem::offset_of!(DispatchDenoiser, frame_index) == 0x1B8);
    assert!(std::mem::offset_of!(DispatchDenoiser, flags) == 0x1BC);
    assert!(std::mem::size_of::<DispatchDenoiser>() == 0x1C0);
    assert!(std::mem::offset_of!(QueryGpuMemory, max_render) == 24);
    assert!(std::mem::offset_of!(QueryGpuMemory, usage) == 48);
    assert!(std::mem::size_of::<QueryGpuMemory>() == 56);
    assert!(std::mem::offset_of!(PrepConstants, sky_depth) == 12);
    assert!(std::mem::offset_of!(PrepConstants, inv_sx) == 16);
    assert!(std::mem::offset_of!(PrepConstants, prev_sx) == 32);
    assert!(std::mem::offset_of!(PrepConstants, c2p) == 48);
    assert!(std::mem::offset_of!(PrepConstants, cam_right) == 112);
    assert!(std::mem::offset_of!(PrepConstants, cam_scale_x) == 124);
    assert!(std::mem::offset_of!(PrepConstants, cam_up) == 128);
    assert!(std::mem::offset_of!(PrepConstants, cam_scale_y) == 140);
    assert!(std::mem::offset_of!(PrepConstants, cam_back) == 144);
    assert!(std::mem::offset_of!(PrepConstants, nov_default) == 156);
    assert!(std::mem::offset_of!(PrepConstants, out_width) == 160);
    assert!(std::mem::offset_of!(PrepConstants, out_height) == 164);
    assert!(std::mem::offset_of!(PrepConstants, scale_shift) == 168);
    assert!(std::mem::size_of::<PrepConstants>() == 176);
};

/// The denoiser's library, beside the FidelityFX loader.
const LIBRARY: &str = "amd_fidelityfx_denoiser_dx12.dll";
const NEEDS: &str = "FSR Ray Regeneration needs an AMD Radeon RX 9000 (RDNA 4) or later";

/// The probe's context size: as small as the runtime takes, to learn
/// whether the device is refused without allocating for a screen.
const PROBE_SIZE: [u32; 2] = [64, 64];

const PREP_SOURCE: &str = include_str!("rayregen_prep.hlsl");
const REPACK_SOURCE: &str = include_str!("rayregen_repack.hlsl");

const GROUP: u32 = 8;
const FRESH_FRAMES: u64 = 4;
const GIVE_UP_AFTER: u64 = 30;
const VIEWS: u32 = 17;
const RING_SLOTS: usize = 6;
const RING_MOST: usize = 48;

/// Internal denoising resolution relative to the title's opaque reflection target
/// (`LARP_RAYREGEN_SCALE=half|full`, default `half`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scale {
    Half,
    Full,
}

fn parse_scale(raw: Option<&str>) -> (Scale, bool) {
    let Some(val) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return (Scale::Half, true);
    };
    match val.to_ascii_lowercase().as_str() {
        "full" | "1" | "native" => (Scale::Full, true),
        "half" | "2" | "0.5" => (Scale::Half, true),
        _ => (Scale::Half, false),
    }
}

fn denoise_size_for(size: [u32; 2], scale: Scale) -> [u32; 2] {
    match scale {
        Scale::Full => size,
        Scale::Half => [size[0].div_ceil(2).max(1), size[1].div_ceil(2).max(1)],
    }
}

static SETTING_MODE: AtomicU8 = AtomicU8::new(0);

/// Sets Ray Regeneration mode from `settings.ini` (`None` = defer to env, `"off"`, `"half"`, `"full"`).
pub fn ask(mode: Option<&str>) {
    let code = match mode.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None => 0,
        Some("off" | "0" | "false") => 1,
        Some("half" | "1" | "on" | "true") => 2,
        Some("full") => 3,
        Some(_) => 0,
    };
    SETTING_MODE.store(code, Relaxed);
}

fn configured_scale() -> Scale {
    match SETTING_MODE.load(Relaxed) {
        2 => return Scale::Half,
        3 => return Scale::Full,
        _ => {}
    }
    static SCALE: OnceLock<Scale> = OnceLock::new();
    *SCALE.get_or_init(|| {
        let raw = std::env::var("LARP_RAYREGEN_SCALE").ok();
        let (scale, valid) = parse_scale(raw.as_deref());
        if !valid {
            tracing::warn!(
                value = raw.as_deref().unwrap_or(""),
                "FSR Ray Regeneration: unrecognized LARP_RAYREGEN_SCALE; defaulting to half"
            );
        }
        scale
    })
}

fn env_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
}

/// Whether Ray Regeneration is asked for (`LARP_RAYREGEN=1` or `settings.ini` `fsr_ray_regeneration = half|full`).
pub fn asked() -> bool {
    match SETTING_MODE.load(Relaxed) {
        1 => false,
        2 | 3 => true,
        _ => {
            static ASKED: OnceLock<bool> = OnceLock::new();
            *ASKED.get_or_init(|| env_on("LARP_RAYREGEN"))
        }
    }
}

static PREPARED: OnceLock<Result<String, String>> = OnceLock::new();
static REFUSED: OnceLock<String> = OnceLock::new();
static ARMED: AtomicBool = AtomicBool::new(false);
static GIVEN_UP: AtomicBool = AtomicBool::new(false);
static DISPATCHED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static DEPTH_INVERTED: AtomicBool = AtomicBool::new(true);
static RESET_PENDING: AtomicBool = AtomicBool::new(false);
static JITTER: AtomicU64 = AtomicU64::new(0);

/// Loads the FidelityFX runtime ([`ffx::prepare`]) and finds whether it has
/// a denoiser this device runs: Ok, the line to print; Err, why not. Asked
/// once; later calls return the first answer.
pub fn prepare() -> Result<String, String> {
    PREPARED.get_or_init(probe).clone()
}

/// [`prepare`] answered Ok.
pub fn ready() -> bool {
    PREPARED.get().is_some_and(Result::is_ok)
}

/// Records why Ray Regeneration stayed disabled after [`prepare`] succeeded.
pub fn refuse(why: String) {
    let _ = REFUSED.set(why);
}

/// Marks Ray Regeneration active for this run (called after `rr_raw` patches are installed).
pub fn arm() {
    ARMED.store(true, Relaxed);
}

/// Whether Ray Regeneration denoising is armed for this run.
pub fn armed() -> bool {
    ARMED.load(Relaxed)
}

/// Whether Ray Regeneration is armed and has not been disabled after repeated failures.
pub(crate) fn active() -> bool {
    armed() && !GIVEN_UP.load(Relaxed)
}

/// Whether Ray Regeneration gave up after consecutive denoiser failures.
pub(crate) fn given_up() -> bool {
    GIVEN_UP.load(Relaxed)
}

fn pack_jitter(jitter: [f32; 2]) -> u64 {
    u64::from(jitter[0].to_bits()) | (u64::from(jitter[1].to_bits()) << 32)
}

fn unpack_jitter(packed: u64) -> [f32; 2] {
    [f32::from_bits(packed as u32), f32::from_bits((packed >> 32) as u32)]
}

pub(crate) fn note_jitter(jitter: [f32; 2]) {
    if jitter[0].is_finite() && jitter[1].is_finite() {
        JITTER.store(pack_jitter(jitter), Relaxed);
    }
}

pub(crate) fn note_depth_inverted(inverted: bool) {
    DEPTH_INVERTED.store(inverted, Relaxed);
}

pub(crate) fn note_reset() {
    RESET_PENDING.store(true, Relaxed);
}

fn current_jitter() -> [f32; 2] {
    unpack_jitter(JITTER.load(Relaxed))
}

fn depth_inverted() -> bool {
    DEPTH_INVERTED.load(Relaxed)
}

/// Human-readable status for diagnostics / settings menu.
pub fn status() -> String {
    if let Some(Err(why)) = PREPARED.get() {
        return format!("Unavailable: {why}.");
    }
    if GIVEN_UP.load(Relaxed) {
        return "Disabled after consecutive denoiser refusals.".to_owned();
    }
    if let Some(why) = REFUSED.get() {
        return format!("Off: {why}.");
    }
    if !armed() {
        return if ready() {
            "Ready (waiting for raw reflection setup).".to_owned()
        } else {
            "Off.".to_owned()
        };
    }
    let ok = DISPATCHED.load(Relaxed);
    let skipped = SKIPPED.load(Relaxed);
    let failed = FAILED.load(Relaxed);
    if ok > 0 {
        format!("Active ({ok} dispatches, {skipped} skipped, {failed} failed).")
    } else {
        "Armed (waiting for opaque reflection resolve and G-buffer).".to_owned()
    }
}

fn probe() -> Result<String, String> {
    ffx::prepare().map_err(|why| format!("AMD's FidelityFX runtime is not there: {why}"))?;
    if ffx::device_removed() {
        return Err("the host device is removed".to_owned());
    }
    let api = ffx::api().ok_or("AMD's FidelityFX runtime is not loaded")?;
    // The loader lists a denoiser only where its library is and the device
    // is one it runs on: on an RX 7900 XTX, with the library there, the list
    // is empty. Which of the two is told by the file.
    let library = std::env::var("LARP_FSR_PATH")
        .map(|folder| std::path::Path::new(folder.trim()).join(LIBRARY))
        .ok()
        .filter(|path| path.is_file());
    let versions = ffx::versions(CREATE_DENOISER);
    let Some((_, newest)) = versions.first() else {
        return Err(match library {
            Some(_) => format!("{LIBRARY} does not run on this device; {NEEDS}"),
            None => format!("no {LIBRARY} beside the FidelityFX loader in LARP_FSR_PATH"),
        });
    };
    let mut backend = ffx::backend().ok_or("no host D3D12 device")?;
    let mut create = CreateDenoiser {
        header: Header::new(CREATE_DENOISER),
        version: VERSION,
        max_render: PROBE_SIZE,
        signal_flags: SIGNAL_INDIRECT_SPECULAR,
        checkerboard_signal_flags: 0,
        flags: 0,
    };
    create.header.next = &mut backend.header;
    let mut context: ffx::Context = std::ptr::null_mut();
    // SAFETY: a chain of descriptions of the SDK's layout (asserted above),
    // alive for the call; no allocator (the runtime's own).
    let made = unsafe { (api.create)(&mut context, &mut create.header, std::ptr::null()) };
    if made != ffx::OK || context.is_null() {
        return Err(format!("{newest} refused this device ({}); {NEEDS}", code_name(made)));
    }
    let provider = ffx::provider(&mut context).unwrap_or_else(|| newest.clone());
    // SAFETY: the context made above, not used after.
    let destroyed = unsafe { (api.destroy)(&mut context, std::ptr::null()) };
    if destroyed != ffx::OK {
        tracing::warn!(code = destroyed, "FSR Ray Regeneration: the probe context was not destroyed");
    }
    let memory = match gpu_memory([3840, 2160]) {
        Some(bytes) => format!("; {} MiB at 3840x2160", bytes.div_ceil(1 << 20)),
        None => String::new(),
    };
    Ok(format!("{provider} runs on this device{memory} (opaque reflections via SIGNAL_INDIRECT_SPECULAR)"))
}

/// The card memory a context of this render size would take, as the
/// runtime expects it before one is made.
fn gpu_memory(max_render: [u32; 2]) -> Option<u64> {
    let api = ffx::api()?;
    let backend = ffx::backend()?;
    let mut usage = MemoryUsage::default();
    let mut q = QueryGpuMemory {
        header: Header::new(QUERY_DENOISER_GPU_MEMORY),
        device: backend.device,
        max_render,
        signal_flags: SIGNAL_INDIRECT_SPECULAR,
        checkerboard_signal_flags: 0,
        flags: 0,
        usage: &mut usage,
    };
    // SAFETY: the query with no context, of the SDK's layout; it writes `usage`.
    (unsafe { (api.query)(std::ptr::null_mut(), &mut q.header) } == ffx::OK).then_some(usage.total)
}

/// `FfxApiReturnCodes` by name.
fn code_name(code: u32) -> String {
    match code {
        ffx::OK => "ok".to_owned(),
        ffx::ERROR => "error".to_owned(),
        ffx::UNKNOWN_DESCTYPE => "unknown description type".to_owned(),
        3 => "runtime error".to_owned(),
        4 => "no provider".to_owned(),
        ffx::PARAMETER => "bad parameter".to_owned(),
        other => format!("code {other}"),
    }
}

type M4 = [[f64; 4]; 4];

fn mul_f64(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| (0..4).map(|k| a[r][k] * b[k][c]).sum())
    })
}

fn to_f32_m4(m: &M4) -> [[f32; 4]; 4] {
    std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] as f32))
}

#[derive(Clone, Copy, Debug)]
struct CameraView {
    to_world: M4,
    from_world: M4,
    to_clip: M4,
    sx: f32,
    sy: f32,
    inv_sx: f32,
    inv_sy: f32,
    proj_a: f32,
    proj_b: f32,
    near: f32,
    far: f32,
    fov: f32,
    position: [f64; 3],
    axes: [[f32; 3]; 4],
}

impl CameraView {
    fn from_camera(camera: &crate::dlssfg::Camera, inverted: bool) -> Option<Self> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        if ![right, up, back, at].iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        let sy = 1.0 / (fov / 2.0).tan();
        let sx = sy / aspect;
        let (a, b) = if inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (to_world[i][j] * sign) as f32);
        Some(Self {
            to_world,
            from_world,
            to_clip,
            sx: sx as f32,
            sy: sy as f32,
            inv_sx: (1.0 / sx) as f32,
            inv_sy: (1.0 / sy) as f32,
            proj_a: a as f32,
            proj_b: b as f32,
            near: near as f32,
            far: far as f32,
            fov: fov as f32,
            position: at,
            axes: [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)],
        })
    }
}

/// Consume an explicit reset even when a resize already removed the old view.
/// Motion vectors, camera delta and the SDK reset flag must agree on history.
fn previous_for_dispatch(
    previous: Option<CameraView>,
    current: &CameraView,
) -> Option<CameraView> {
    if RESET_PENDING.swap(false, Relaxed) {
        return None;
    }
    previous.filter(|prev| !camera_cut(current, prev))
}

fn camera_cut(curr: &CameraView, prev: &CameraView) -> bool {
    let angle = (curr.fov.min(prev.fov) * 0.35).clamp(0.15, 0.45);
    let min_dot = angle.cos();
    let turned = (0..3).any(|i| (0..3).map(|j| curr.axes[i][j] * prev.axes[i][j]).sum::<f32>() < min_dot);
    let moved = (0..3).map(|j| (curr.axes[3][j] - prev.axes[3][j]).powi(2)).sum::<f32>() > 25.0;
    let zoomed = (curr.fov / prev.fov - 1.0).abs() > 0.15;
    turned || moved || zoomed
}

fn curr_to_prev_view(curr: &CameraView, prev: &CameraView) -> [[f32; 4]; 4] {
    to_f32_m4(&mul_f64(&curr.to_world, &prev.from_world))
}

fn depth_srv_format(fmt: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match fmt {
        DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_D32_FLOAT_S8X24_UINT
        | DXGI_FORMAT_R32G8X24_TYPELESS
        | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_R24_UNORM_X8_TYPELESS => {
            DXGI_FORMAT_R24_UNORM_X8_TYPELESS
        }
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_R16_UNORM => DXGI_FORMAT_R16_UNORM,
        _ => return None,
    })
}

struct Runtime {
    context: Mutex<ffx::Context>,
    max_render: [u32; 2],
}

// SAFETY: FidelityFX context handles are synchronized through `self.context`.
unsafe impl Send for Runtime {}
unsafe impl Sync for Runtime {}

impl Drop for Runtime {
    fn drop(&mut self) {
        if ffx::device_removed() {
            return;
        }
        let Some(api) = ffx::api() else { return };
        let ctx = self.context.get_mut().unwrap_or_else(|e| e.into_inner());
        if !ctx.is_null() {
            // SAFETY: owned context no longer referenced by any in-flight list.
            let code = unsafe { (api.destroy)(ctx, std::ptr::null()) };
            if code != ffx::OK {
                tracing::warn!(code, "FSR Ray Regeneration: context destroy returned error");
            }
        }
    }
}

impl Runtime {
    fn create(size: [u32; 2], scale: Scale) -> Result<Arc<Self>, String> {
        let api = ffx::api().ok_or("no FidelityFX runtime")?;
        let mut backend = ffx::backend().ok_or("no host D3D12 device")?;
        let mut create = CreateDenoiser {
            header: Header::new(CREATE_DENOISER),
            version: VERSION,
            max_render: size,
            signal_flags: SIGNAL_INDIRECT_SPECULAR,
            checkerboard_signal_flags: 0,
            flags: 0,
        };
        create.header.next = &mut backend.header;
        let mut context: ffx::Context = std::ptr::null_mut();
        // SAFETY: validated ABI chain alive for the call.
        let code = unsafe { (api.create)(&mut context, &mut create.header, std::ptr::null()) };
        if code != ffx::OK || context.is_null() {
            return Err(format!("ffxCreateContext failed ({})", code_name(code)));
        }
        tracing::info!(?size, ?scale, "FSR Ray Regeneration: created denoiser context (SIGNAL_INDIRECT_SPECULAR)");
        Ok(Arc::new(Self {
            context: Mutex::new(context),
            max_render: size,
        }))
    }
}

struct Targets {
    size: [u32; 2],
    linear_depth: ID3D12Resource,
    motion_vectors: ID3D12Resource,
    normals: ID3D12Resource,
    specular_albedo: ID3D12Resource,
    signal_in: ID3D12Resource,
    signal_out: ID3D12Resource,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Targets {}
unsafe impl Sync for Targets {}

impl Targets {
    fn create(device: &ID3D12Device, size: [u32; 2]) -> Result<Self, String> {
        let make = |format: DXGI_FORMAT, name: &str| {
            crate::rr::convert::create_texture(device, size, format)
                .map_err(|e| format!("failed creating {name} ({}x{}): {e}", size[0], size[1]))
        };
        Ok(Self {
            size,
            linear_depth: make(DXGI_FORMAT_R32_FLOAT, "RayRegen linear depth")?,
            motion_vectors: make(DXGI_FORMAT_R16G16B16A16_FLOAT, "RayRegen motion vectors")?,
            normals: make(DXGI_FORMAT_R16G16B16A16_FLOAT, "RayRegen normals")?,
            specular_albedo: make(DXGI_FORMAT_R16G16B16A16_FLOAT, "RayRegen specular albedo")?,
            signal_in: make(DXGI_FORMAT_R16G16B16A16_FLOAT, "RayRegen signal in")?,
            signal_out: make(DXGI_FORMAT_R16G16B16A16_FLOAT, "RayRegen signal out")?,
        })
    }
}

struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
unsafe impl Sync for Pass {}

impl Pass {
    fn from_bytecode(device: &ID3D12Device, code: &[u8]) -> Result<Self, String> {
        // SAFETY: compiled DXBC bytecode embedding `[RootSignature(RS)]`.
        unsafe {
            let root: ID3D12RootSignature = device
                .CreateRootSignature(0, code)
                .map_err(|e| format!("CreateRootSignature: {e}"))?;
            let pso: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .map_err(|e| format!("CreateComputePipelineState: {e}"))?;
            Ok(Self { root, pso })
        }
    }
}

fn prep_pass(device: &ID3D12Device, kinds: crate::rr::convert::Kinds) -> Result<&'static Pass, String> {
    static MADE: OnceLock<Result<(crate::rr::convert::Kinds, Pass), String>> = OnceLock::new();
    let entry = MADE.get_or_init(|| {
        let source = format!("{}{PREP_SOURCE}", kinds.defines());
        let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .map_err(|e| format!("prep HLSL compile: {e}"))?;
        let pass = Pass::from_bytecode(device, &code)?;
        Ok((kinds, pass))
    });
    match entry {
        Ok((k, p)) if *k == kinds => Ok(p),
        Ok((k, _)) => Err(format!("prep compiled for {k:?}, asked for {kinds:?}")),
        Err(why) => Err(why.clone()),
    }
}

fn repack_pass(device: &ID3D12Device) -> Result<&'static Pass, String> {
    static MADE: OnceLock<Result<Pass, String>> = OnceLock::new();
    let entry = MADE.get_or_init(|| {
        let code = crate::host::compile(REPACK_SOURCE, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .map_err(|e| format!("repack HLSL compile: {e}"))?;
        Pass::from_bytecode(device, &code)
    });
    entry.as_ref().map_err(Clone::clone)
}

struct Ring {
    heap: ID3D12DescriptorHeap,
    tokens: Vec<Arc<()>>,
    next: usize,
}

impl Ring {
    fn new(heap: ID3D12DescriptorHeap, slots: usize) -> Self {
        Self {
            heap,
            tokens: (0..slots).map(|_| Arc::new(())).collect(),
            next: 0,
        }
    }

    fn take(&mut self) -> Option<(usize, Arc<()>)> {
        let len = self.tokens.len();
        let slot = (0..len)
            .map(|i| (self.next + i) % len)
            .find(|&s| Arc::strong_count(&self.tokens[s]) == 1)?;
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        self.next = (slot + 1) % len;
        Some((slot, self.tokens[slot].clone()))
    }
}

struct HeldRing(Option<Ring>);
// SAFETY: D3D12 descriptor heaps are free-threaded; accessed under `RING`.
unsafe impl Send for HeldRing {}
static RING: Mutex<HeldRing> = Mutex::new(HeldRing(None));

fn make_heap(device: &ID3D12Device, descriptors: u32) -> windows::core::Result<ID3D12DescriptorHeap> {
    // SAFETY: plain shader-visible CBV/SRV/UAV heap creation.
    unsafe {
        device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            NumDescriptors: descriptors,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            ..Default::default()
        })
    }
}

fn views_slot(list: &HostList, device: &ID3D12Device) -> Result<(ID3D12DescriptorHeap, usize), String> {
    let mut guard = RING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = guard.0.as_mut()
        && let Some((slot, token)) = r.take()
    {
        list.hold(Box::new(token));
        return Ok((r.heap.clone(), slot));
    }
    let slots = guard.0.as_ref().map_or(RING_SLOTS, |r| r.tokens.len() * 2);
    if slots <= RING_MOST {
        let heap = make_heap(device, VIEWS * slots as u32)
            .map_err(|e| format!("failed creating RayRegen descriptor heap: {e}"))?;
        let r = guard.0.insert(Ring::new(heap, slots));
        if let Some((slot, token)) = r.take() {
            list.hold(Box::new(token));
            return Ok((r.heap.clone(), slot));
        }
    }
    static WARNED: AtomicBool = AtomicBool::new(false);
    if !WARNED.swap(true, Relaxed) {
        tracing::warn!(
            most = RING_MOST,
            "FSR Ray Regeneration: descriptor ring full; allocating overflow heaps per frame"
        );
    }
    Ok((
        make_heap(device, VIEWS).map_err(|e| format!("failed creating overflow RayRegen descriptor heap: {e}"))?,
        0,
    ))
}

#[derive(Default)]
struct State {
    runtime: Option<Arc<Runtime>>,
    targets: Option<Arc<Targets>>,
    prev_view: Option<CameraView>,
    frame_index: u32,
    failed_in_a_row: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    runtime: None,
    targets: None,
    prev_view: None,
    frame_index: 0,
    failed_in_a_row: 0,
});

/// Releases persistent denoiser context, intermediate textures, descriptor ring, and history.
pub(crate) fn release() {
    let (runtime, targets) = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.prev_view = None;
        s.failed_in_a_row = 0;
        (s.runtime.take(), s.targets.take())
    };
    drop(targets);
    drop(runtime);
    let ring = RING.lock().unwrap_or_else(|e| e.into_inner()).0.take();
    drop(ring);
}

/// A missed opaque resolve breaks temporal continuity even if the camera
/// has barely moved. Leave the request pending until a dispatch can run.
fn skip_gap(why: &str) {
    note_reset();
    SKIPPED.fetch_add(1, Relaxed);
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last != why {
        tracing::warn!("FSR Ray Regeneration: skipped ({why}); leaving raw reflection output");
        why.clone_into(&mut last);
    }
}

fn record_failure(why: &str) {
    FAILED.fetch_add(1, Relaxed);
    let (streak, give_up) = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.prev_view = None;
        s.failed_in_a_row += 1;
        let streak = s.failed_in_a_row;
        let give_up = streak >= GIVE_UP_AFTER && !GIVEN_UP.swap(true, Relaxed);
        (streak, give_up)
    };
    if streak == 1 {
        tracing::warn!("FSR Ray Regeneration: {why}");
    }
    if give_up {
        tracing::warn!("FSR Ray Regeneration: {GIVE_UP_AFTER} consecutive failures; disabled for this run");
        release();
    }
}

/// Legacy `ResourceBarrier` transitions for private `Targets` textures, avoiding
/// Enhanced/legacy barrier mixing across `ffxDispatch` (whose DX12 backend uses legacy states).
fn legacy_transitions<const N: usize>(
    list: &ID3D12GraphicsCommandList,
    resources: [&ID3D12Resource; N],
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) {
    let barriers: [D3D12_RESOURCE_BARRIER; N] = std::array::from_fn(|i| D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: unsafe { std::mem::transmute_copy(resources[i]) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    });
    // SAFETY: live private resources owned by `Targets` / held on `list` for the duration of GPU execution.
    unsafe { list.ResourceBarrier(&barriers) };
}

fn depth_bounds(near: f32, far: f32) -> (f32, f32, f32) {
    let near_bound = near.max(1e-3);
    let far_bound = (far * 0.99).clamp(near_bound + 1.0, 1e6);
    let sky_depth = -(far_bound + 100.0).max(1e6);
    (near_bound, far_bound, sky_depth)
}

fn held_tex(
    list: &HostList,
    resource: usize,
    name: &str,
    size: [u32; 2],
    held: &mut Vec<crate::resource::Held>,
) -> Result<ID3D12Resource, String> {
    let pinned = crate::resource::held_texture(resource).ok_or_else(|| format!("{name} released"))?;
    let this = pinned.get();
    held.push(pinned);
    let tex = crate::dlss::input_resource(list, this).ok_or_else(|| format!("{name} has no host copy"))?;
    // SAFETY: live D3D12 resource.
    let desc = unsafe { tex.GetDesc() };
    let plain = desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.SampleDesc.Count == 1
        && desc.DepthOrArraySize == 1;
    if !plain {
        return Err(format!("{name} is not a plain 2D texture"));
    }
    if desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE) {
        return Err(format!("{name} denies SRV binding"));
    }
    if desc.Width < u64::from(size[0]) || desc.Height < size[1] {
        return Err(format!(
            "{name} is {}x{}, smaller than {}x{}",
            desc.Width, desc.Height, size[0], size[1]
        ));
    }
    list.keep(tex);
    Ok(tex.clone())
}

#[allow(clippy::too_many_arguments)]
fn write_views(
    device: &ID3D12Device,
    heap: &ID3D12DescriptorHeap,
    slot: usize,
    inputs: [&crate::rr::convert::Input<'_>; 3],
    depth: (&ID3D12Resource, DXGI_FORMAT),
    hit: Option<&ID3D12Resource>,
    rays: &ID3D12Resource,
    targets: &Targets,
    first: &ID3D12Resource,
    second: Option<&ID3D12Resource>,
) -> (D3D12_GPU_DESCRIPTOR_HANDLE, D3D12_GPU_DESCRIPTOR_HANDLE) {
    let srv = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MipLevels: 1,
                ..Default::default()
            },
        },
    };
    let uav = |format: DXGI_FORMAT| D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_UAV::default(),
        },
    };
    // SAFETY: live resources written into a ring slot no in-flight list references.
    unsafe {
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        let offset = slot * VIEWS as usize * step;
        let cpu = heap.GetCPUDescriptorHandleForHeapStart().ptr + offset;
        let gpu = heap.GetGPUDescriptorHandleForHeapStart().ptr + offset as u64;
        let at = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu + i * step };

        for (i, input) in inputs.iter().enumerate() {
            device.CreateShaderResourceView(
                input.texture,
                Some(&srv(crate::rr::convert::view_format(input))),
                at(i),
            );
        }
        device.CreateShaderResourceView(depth.0, Some(&srv(depth.1)), at(3));
        let hit_fmt = hit.map_or(DXGI_FORMAT_R32_FLOAT, |h| h.GetDesc().Format);
        device.CreateShaderResourceView(hit, Some(&srv(hit_fmt)), at(4));

        device.CreateUnorderedAccessView(&targets.linear_depth, None, Some(&uav(DXGI_FORMAT_R32_FLOAT)), at(5));
        device.CreateUnorderedAccessView(
            &targets.motion_vectors,
            None,
            Some(&uav(DXGI_FORMAT_R16G16B16A16_FLOAT)),
            at(6),
        );
        device.CreateUnorderedAccessView(&targets.normals, None, Some(&uav(DXGI_FORMAT_R16G16B16A16_FLOAT)), at(7));
        device.CreateUnorderedAccessView(
            &targets.specular_albedo,
            None,
            Some(&uav(DXGI_FORMAT_R16G16B16A16_FLOAT)),
            at(8),
        );
        device.CreateUnorderedAccessView(&targets.signal_in, None, Some(&uav(DXGI_FORMAT_R16G16B16A16_FLOAT)), at(9));
        device.CreateUnorderedAccessView(first, None, Some(&uav(DXGI_FORMAT_R32_UINT)), at(10));

        device.CreateShaderResourceView(&targets.signal_out, Some(&srv(DXGI_FORMAT_R16G16B16A16_FLOAT)), at(11));
        device.CreateShaderResourceView(rays, Some(&srv(DXGI_FORMAT_R32_UINT)), at(12));
        device.CreateShaderResourceView(&targets.linear_depth, Some(&srv(DXGI_FORMAT_R32_FLOAT)), at(13));
        device.CreateShaderResourceView(depth.0, Some(&srv(depth.1)), at(14));
        device.CreateUnorderedAccessView(first, None, Some(&uav(DXGI_FORMAT_R32_UINT)), at(15));
        device.CreateUnorderedAccessView(second.unwrap_or(first), None, Some(&uav(DXGI_FORMAT_R32_UINT)), at(16));

        (
            D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu },
            D3D12_GPU_DESCRIPTOR_HANDLE {
                ptr: gpu + (11 * step) as u64,
            },
        )
    }
}

/// Runs AMD FSR Ray Regeneration (`SIGNAL_INDIRECT_SPECULAR`) over the title's
/// opaque reflection outputs produced by `rr/raw_energy.hlsl`.
/// Returns `true` if GPU state on `list` was modified (caller should invalidate cached state).
pub(crate) fn denoise_opaque_specular(
    list: &HostList,
    size: [u32; 2],
    gate: Option<u64>,
    rays: &ID3D12Resource,
    frame_gpu: u64,
    first: &ID3D12Resource,
    second: Option<&ID3D12Resource>,
) -> bool {
    if !active() {
        return false;
    }
    if ffx::device_removed() || list.compute || size[0] == 0 || size[1] == 0 {
        skip_gap("no usable graphics dispatch");
        return false;
    }
    let (Some(host), Some(api)) = (crate::host::host(), ffx::api()) else {
        skip_gap("host device or FidelityFX runtime unavailable");
        return false;
    };
    let map = match crate::rr::map() {
        Some(Ok(map)) => map,
        Some(Err(why)) => {
            skip_gap(&format!("invalid LARP_RR_GBUFFER: {why}"));
            return false;
        }
        None => {
            skip_gap("LARP_RR_GBUFFER=none");
            return false;
        }
    };
    let now = crate::queue::presented() + 1;
    let Some(bound) = crate::rr::gbuffer::latest_for(size) else {
        skip_gap("G-buffer pass not seen at render size");
        return false;
    };
    if now.saturating_sub(bound.frame) > FRESH_FRAMES {
        skip_gap("G-buffer pass stale");
        return false;
    }
    if bound.depth == 0 {
        skip_gap("G-buffer depth target missing");
        return false;
    }
    let inverted = depth_inverted();
    let Some(curr_view) = crate::dlssfg::title_camera().and_then(|c| CameraView::from_camera(&c, inverted)) else {
        skip_gap("camera viewport unavailable");
        return false;
    };

    // Run non-mutating checks and resource allocations before `held_tex` touches `list`.
    let gate_gpu = match gate.or_else(crate::shadow::zeros) {
        Some(addr) => addr,
        None => {
            skip_gap("no zero buffer for repack gate");
            return false;
        }
    };
    let slot_addr = |slot: usize, name: &str| {
        bound.slots.get(slot).copied().ok_or_else(|| format!("{name} slot {slot} missing"))
    };
    let rough_slot = match map.roughness {
        crate::rr::Roughness::Packed => map.normals,
        crate::rr::Roughness::Slot(s) | crate::rr::Roughness::Gloss(s) => s,
    };
    let (normals_addr, rough_addr, specular_addr) = match (
        slot_addr(map.normals, "normals"),
        slot_addr(rough_slot, "roughness"),
        slot_addr(map.specular, "specular"),
    ) {
        (Ok(n), Ok(r), Ok(s)) => (n, r, s),
        (Err(why), _, _) | (_, Err(why), _) | (_, _, Err(why)) => {
            skip_gap(&why);
            return false;
        }
    };
    let kinds = crate::rr::convert::Kinds::of(map);
    let prep = match prep_pass(&host.device, kinds) {
        Ok(p) => p,
        Err(why) => {
            skip_gap(&why);
            return false;
        }
    };
    let repack = match repack_pass(&host.device) {
        Ok(p) => p,
        Err(why) => {
            skip_gap(&why);
            return false;
        }
    };
    let scale = configured_scale();
    let denoise_size = denoise_size_for(size, scale);
    let (runtime, targets) = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let mut dropped_runtime = None;
        let mut dropped_targets = None;
        if s.runtime.as_ref().is_none_or(|r| r.max_render != denoise_size) {
            dropped_runtime = s.runtime.take();
            match Runtime::create(denoise_size, scale) {
                Ok(rt) => {
                    s.runtime = Some(rt);
                    s.prev_view = None;
                }
                Err(why) => {
                    drop(s);
                    drop(dropped_runtime);
                    record_failure(&why);
                    return false;
                }
            }
        }
        if s.targets.as_ref().is_none_or(|t| t.size != denoise_size) {
            dropped_targets = s.targets.take();
            match Targets::create(&host.device, denoise_size) {
                Ok(t) => s.targets = Some(Arc::new(t)),
                Err(why) => {
                    drop(s);
                    drop(dropped_targets);
                    drop(dropped_runtime);
                    record_failure(&why);
                    return false;
                }
            }
        }
        let pair = (s.runtime.clone().unwrap(), s.targets.clone().unwrap());
        drop(s);
        drop(dropped_targets);
        drop(dropped_runtime);
        pair
    };
    let (heap, slot) = match views_slot(list, &host.device) {
        Ok(pair) => pair,
        Err(why) => {
            skip_gap(&why);
            return false;
        }
    };
    let Some((cb_gpu, cb_mapped)) = list.scratch(256) else {
        skip_gap("no scratch space for prep constants");
        return false;
    };

    let mut held = Vec::new();
    let normals_in = match held_tex(list, normals_addr, "normals", size, &mut held) {
        Ok(t) => t,
        Err(why) => {
            skip_gap(&why);
            return false;
        }
    };
    let rough_in = if rough_slot == map.normals {
        normals_in.clone()
    } else {
        match held_tex(list, rough_addr, "roughness", size, &mut held) {
            Ok(t) => t,
            Err(why) => {
                skip_gap(&why);
                return false;
            }
        }
    };
    let specular_in = match held_tex(list, specular_addr, "specular", size, &mut held) {
        Ok(t) => t,
        Err(why) => {
            skip_gap(&why);
            return false;
        }
    };
    let depth_in = match held_tex(list, bound.depth, "depth", size, &mut held) {
        Ok(t) => t,
        Err(why) => {
            skip_gap(&why);
            return false;
        }
    };
    // SAFETY: live D3D12 resource.
    let depth_desc = unsafe { depth_in.GetDesc() };
    let Some(depth_fmt) = depth_srv_format(depth_desc.Format) else {
        skip_gap(&format!("unsupported depth format {}", depth_desc.Format.0));
        return false;
    };
    let inputs = [
        crate::rr::convert::Input {
            texture: &normals_in,
            view_format: map.pass[map.normals],
        },
        crate::rr::convert::Input {
            texture: &rough_in,
            view_format: map.pass[rough_slot],
        },
        crate::rr::convert::Input {
            texture: &specular_in,
            view_format: map.pass[map.specular],
        },
    ];
    if let Some(why) = map.plain_normals_refused(crate::rr::convert::view_format(&inputs[0]).0 as u32) {
        skip_gap(&format!("normals: {why}"));
        return false;
    }
    let hit_in = crate::rr::latest_hit_distance(now)
        .and_then(|addr| held_tex(list, addr, "specular hit distance", [1, 1], &mut held).ok())
        .filter(|t| matches!(unsafe { t.GetDesc() }.Format.0 as u32, 41 | 54));

    let (prev_view, frame_index) = {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let previous = previous_for_dispatch(s.prev_view, &curr_view);
        let idx = s.frame_index;
        s.frame_index = s.frame_index.wrapping_add(1);
        (previous, idx)
    };
    let force_reset = prev_view.is_none();

    let (near_bound, far_bound, sky_depth) = depth_bounds(curr_view.near, curr_view.far);
    let (prev_sx, prev_sy, c2p, has_prev) = match prev_view {
        Some(prev) => (prev.sx, prev.sy, curr_to_prev_view(&curr_view, &prev), true),
        None => (curr_view.sx, curr_view.sy, [[0.0; 4]; 4], false),
    };
    let prep_flags = u32::from(hit_in.is_some())
        | (u32::from(inverted) << 1)
        | (u32::from(has_prev) << 2)
        | (1u32 << 3);
    let cb = PrepConstants {
        width: size[0],
        height: size[1],
        flags: prep_flags,
        sky_depth,
        inv_sx: curr_view.inv_sx,
        inv_sy: curr_view.inv_sy,
        proj_a: curr_view.proj_a,
        proj_b: curr_view.proj_b,
        prev_sx,
        prev_sy,
        near_z: curr_view.near,
        far_z: curr_view.far,
        c2p,
        cam_right: curr_view.axes[0],
        cam_scale_x: curr_view.sx,
        cam_up: curr_view.axes[1],
        cam_scale_y: curr_view.sy,
        cam_back: [
            -curr_view.axes[2][0],
            -curr_view.axes[2][1],
            -curr_view.axes[2][2],
        ],
        nov_default: crate::rr::convert::NOV,
        out_width: denoise_size[0],
        out_height: denoise_size[1],
        scale_shift: u32::from(scale == Scale::Half),
        pad0: 0,
    };
    // SAFETY: `cb_mapped` owns 256 writable bytes until GPU completion.
    unsafe {
        std::ptr::copy_nonoverlapping(std::ptr::from_ref(&cb).cast::<u8>(), cb_mapped, size_of::<PrepConstants>());
        std::ptr::write_bytes(cb_mapped.add(size_of::<PrepConstants>()), 0, 256 - size_of::<PrepConstants>());
    }

    let (prep_table, repack_table) = write_views(
        &host.device,
        &heap,
        slot,
        [&inputs[0], &inputs[1], &inputs[2]],
        (&depth_in, depth_fmt),
        hit_in.as_ref(),
        rays,
        &targets,
        first,
        second,
    );

    list.hold(Box::new(held));
    list.hold(Box::new(runtime.clone()));
    list.keep(&heap);
    list.keep(rays);
    for t in [
        &targets.linear_depth,
        &targets.motion_vectors,
        &targets.normals,
        &targets.specular_albedo,
        &targets.signal_in,
        &targets.signal_out,
        first,
    ] {
        list.keep(t);
    }
    if let Some(s) = second {
        list.keep(s);
    }
    list.mark_work();

    // Step A: Prepare denoiser guides and unpack RGB9E5 signal from `first`.
    crate::cardzones::own(list, "layer: fsr rayregen prep");
    let prep_targets = [
        &targets.linear_depth,
        &targets.motion_vectors,
        &targets.normals,
        &targets.specular_albedo,
        &targets.signal_in,
    ];
    legacy_transitions(
        &list.list,
        prep_targets,
        D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
    );
    // SAFETY: open graphics list, live shader-visible heap, root signature, PSO, and CBV.
    unsafe {
        list.list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.list.SetComputeRootSignature(&prep.root);
        list.list.SetPipelineState(&prep.pso);
        list.list.SetComputeRootConstantBufferView(0, cb_gpu);
        list.list.SetComputeRootDescriptorTable(1, prep_table);
        list.list.Dispatch(denoise_size[0].div_ceil(GROUP), denoise_size[1].div_ceil(GROUP), 1);
    }
    legacy_transitions(
        &list.list,
        prep_targets,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
    );

    // Step B: Dispatch AMD FSR Ray Regeneration (SIGNAL_INDIRECT_SPECULAR).
    crate::cardzones::own(list, "layer: fsr rayregen ffx");
    legacy_transitions(
        &list.list,
        [&targets.signal_out],
        D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
    );
    let delta = prev_view.map_or([0.0; 3], |prev| {
        [0, 1, 2].map(|i| (prev.position[i] - curr_view.position[i]) as f32)
    });
    let mut signal_desc = DispatchIndirectSpecular {
        header: Header::new(DISPATCH_INDIRECT_SPECULAR),
        signal: DenoiserSignal {
            input: ffx::resource(&targets.signal_in, ffx::STATE_PIXEL_COMPUTE_READ),
            output: ffx::resource(&targets.signal_out, ffx::STATE_UNORDERED_ACCESS),
            checkerboard_origin: 0,
        },
    };
    let j = current_jitter();
    let jitter_offsets = if scale == Scale::Half { [j[0] * 0.5, j[1] * 0.5] } else { j };
    let mut dispatch = DispatchDenoiser {
        header: Header::new(DISPATCH_DENOISER),
        command_list: list.list.as_raw(),
        linear_depth: ffx::resource(&targets.linear_depth, ffx::STATE_PIXEL_COMPUTE_READ),
        motion_vectors: ffx::resource(&targets.motion_vectors, ffx::STATE_PIXEL_COMPUTE_READ),
        normals: ffx::resource(&targets.normals, ffx::STATE_PIXEL_COMPUTE_READ),
        specular_albedo: ffx::resource(&targets.specular_albedo, ffx::STATE_PIXEL_COMPUTE_READ),
        diffuse_albedo: ffx::Resource::NONE,
        motion_vector_scale: [1.0, 1.0, 1.0],
        jitter_offsets,
        camera_position_delta: delta,
        view: to_f32_m4(&curr_view.from_world),
        projection: to_f32_m4(&curr_view.to_clip),
        linear_depth_bounds: [near_bound, far_bound],
        render_size: denoise_size,
        frame_index,
        flags: DISPATCH_NON_ENCODED_ALBEDO | if force_reset { DISPATCH_RESET } else { 0 },
    };
    dispatch.header.next = &mut signal_desc.header;
    let result = {
        let mut ctx = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: serialized context, verified ABI chain, live command list & resources.
        unsafe { (api.dispatch)(&mut *ctx, &dispatch.header) }
    };
    legacy_transitions(
        &list.list,
        [&targets.signal_out],
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_ALL_SHADER_RESOURCE,
    );
    barriers::sync_wait(list);

    if result != ffx::OK {
        record_failure(&format!("ffxDispatch failed ({})", code_name(result)));
        return true;
    }

    // Step C: Repack denoised RGB into the title's opaque reflection outputs.
    crate::cardzones::own(list, "layer: fsr rayregen repack");
    let repack_flags = u32::from(second.is_some())
        | (u32::from(gate.is_some()) << 1)
        | (u32::from(scale == Scale::Half) << 2)
        | (u32::from(inverted) << 3);
    let repack_cb = [
        size[0],
        size[1],
        repack_flags,
        denoise_size[0],
        denoise_size[1],
        curr_view.proj_a.to_bits(),
        curr_view.proj_b.to_bits(),
        sky_depth.to_bits(),
    ];
    let frame_srv = if frame_gpu != 0 { frame_gpu } else { gate_gpu };
    // SAFETY: open graphics list, live shader-visible heap, root signature, PSO, gate & frame SRVs.
    unsafe {
        list.list.SetDescriptorHeaps(&[Some(heap)]);
        list.list.SetComputeRootSignature(&repack.root);
        list.list.SetPipelineState(&repack.pso);
        list.list.SetComputeRoot32BitConstants(0, 8, repack_cb.as_ptr().cast(), 0);
        list.list.SetComputeRootShaderResourceView(1, gate_gpu);
        list.list.SetComputeRootShaderResourceView(2, frame_srv);
        list.list.SetComputeRootDescriptorTable(3, repack_table);
        list.list.Dispatch(size[0].div_ceil(GROUP), size[1].div_ceil(GROUP), 1);
    }
    barriers::sync_wait(list);

    {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.prev_view = Some(curr_view);
        s.failed_in_a_row = 0;
    }
    let count = DISPATCHED.fetch_add(1, Relaxed) + 1;
    if count == 1 {
        tracing::info!(?size, "FSR Ray Regeneration: first opaque specular denoise recorded");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_1_2_1() {
        assert_eq!(VERSION >> 22, 1);
        assert_eq!((VERSION >> 12) & 0x3ff, 2);
        assert_eq!(VERSION & 0xfff, 1);
    }

    #[test]
    fn description_types_are_the_denoiser_effects() {
        assert_eq!(CREATE_DENOISER & 0xffff_0000, 0x0005_0000);
        assert_eq!(CREATE_DENOISER & 0xffff, 0x01);
        assert_eq!(DISPATCH_DENOISER & 0xffff, 0x41);
        assert_eq!(DISPATCH_INDIRECT_SPECULAR & 0xffff, 0x48);
        assert_eq!(QUERY_DENOISER_GPU_MEMORY & 0xffff, 0x82);
    }

    #[test]
    fn shaders_compile_under_fxc_for_all_kind_permutations() {
        for oct24 in [false, true] {
            for gloss in [false, true] {
                for specular in 0..=2 {
                    let kinds = crate::rr::convert::Kinds {
                        oct24,
                        rough_channel: if oct24 && gloss { 3 } else { 0 },
                        gloss,
                        specular,
                        fold_clean: false,
                        water: false,
                    };
                    let prep_src = format!("{}{PREP_SOURCE}", kinds.defines());
                    let prep = crate::host::compile(&prep_src, windows::core::s!("main"), windows::core::s!("cs_5_1"))
                        .unwrap_or_else(|e| panic!("rayregen_prep.hlsl failed for {kinds:?}: {e}"));
                    assert!(!prep.is_empty());
                }
            }
        }
        let repack = crate::host::compile(REPACK_SOURCE, windows::core::s!("main"), windows::core::s!("cs_5_1"))
            .expect("rayregen_repack.hlsl must compile under FXC cs_5_1");
        assert!(!repack.is_empty());
    }

    #[test]
    fn depth_srv_format_maps_depth_and_rejects_color() {
        assert_eq!(depth_srv_format(DXGI_FORMAT_D32_FLOAT), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(depth_srv_format(DXGI_FORMAT_R32_TYPELESS), Some(DXGI_FORMAT_R32_FLOAT));
        assert_eq!(
            depth_srv_format(DXGI_FORMAT_D32_FLOAT_S8X24_UINT),
            Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS)
        );
        assert_eq!(
            depth_srv_format(DXGI_FORMAT_R32G8X24_TYPELESS),
            Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS)
        );
        assert_eq!(
            depth_srv_format(DXGI_FORMAT_D24_UNORM_S8_UINT),
            Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS)
        );
        assert_eq!(
            depth_srv_format(DXGI_FORMAT_R24G8_TYPELESS),
            Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS)
        );
        assert_eq!(depth_srv_format(DXGI_FORMAT_D16_UNORM), Some(DXGI_FORMAT_R16_UNORM));
        assert_eq!(depth_srv_format(DXGI_FORMAT_R16_TYPELESS), Some(DXGI_FORMAT_R16_UNORM));
        assert_eq!(depth_srv_format(DXGI_FORMAT_R8G8B8A8_UNORM), None);
    }

    #[test]
    fn sky_depth_always_exceeds_far_bound() {
        for (near, far) in [(0.01, 500.0), (0.1, 120_000.0), (0.1, 2_000_000.0)] {
            let (nb, fb, sky) = depth_bounds(near, far);
            assert!(nb > 0.0 && fb > nb);
            assert!(sky < 0.0 && sky.abs() > fb, "sky={sky} must lie outside [0, {fb}]");
        }
    }

    #[test]
    fn jitter_pack_round_trips_atomically() {
        let vals = [-0.4375f32, 0.3125f32];
        assert_eq!(unpack_jitter(pack_jitter(vals)), vals);
        assert_eq!(unpack_jitter(pack_jitter([0.0, -0.0])).map(f32::to_bits), [0.0f32.to_bits(), (-0.0f32).to_bits()]);
    }

    #[test]
    fn pack_rgb9e5_matches_raw_energy_hlsl_verbatim() {
        let raw_energy = include_str!("rrraw/energy.rs");
        let extract = |src: &str| {
            let start = src.find("uint pack_title_rgb9e5(").expect("pack_title_rgb9e5 missing");
            let end = start + src[start..].find('}').expect("pack_title_rgb9e5 unclosed") + 1;
            src[start..end].replace("\r\n", "\n")
        };
        assert_eq!(extract(REPACK_SOURCE), extract(raw_energy));
    }

    #[test]
    fn missed_camera_or_resize_discards_exactly_one_history() {
        let camera = crate::dlssfg::Camera {
            matrix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            near: 0.1,
            far: 1000.0,
            fov_degrees: 60.0,
            aspect: 16.0 / 9.0,
        };
        let view = CameraView::from_camera(&camera, true).unwrap();
        let previous = |old| previous_for_dispatch(old, &view);
        assert!(previous(None).is_none());
        assert!(previous(Some(view)).is_some());
        // A missed camera must invalidate even an otherwise perfect match.
        skip_gap("camera viewport unavailable");
        assert!(previous(Some(view)).is_none());
        assert!(previous(Some(view)).is_some());
        // Simultaneous resize and reset used to consume two successive frames.
        note_reset();
        assert!(previous(None).is_none());
        assert!(previous(Some(view)).is_some());
    }

    #[test]
    fn camera_reprojection_rotation_translation_and_cut() {
        let cam = |pos: [f32; 3], yaw: f32, fov: f32| {
            let (s, c) = yaw.sin_cos();
            crate::dlssfg::Camera {
                matrix: [
                    [c, 0.0, -s, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [s, 0.0, c, 0.0],
                    [pos[0], pos[1], pos[2], 1.0],
                ],
                near: 0.1,
                far: 1000.0,
                fov_degrees: fov,
                aspect: 16.0 / 9.0,
            }
        };
        let a = CameraView::from_camera(&cam([10.0, 20.0, 30.0], 0.0, 60.0), true).unwrap();
        let id = curr_to_prev_view(&a, &a);
        for r in 0..4 {
            for c in 0..4 {
                let want = if r == c { 1.0 } else { 0.0 };
                assert!((id[r][c] - want).abs() < 1e-5, "id[{r}][{c}] = {}", id[r][c]);
            }
        }
        // Check rotated camera `b` maps a point in `b`'s view space back into `a`'s view space.
        let b = CameraView::from_camera(&cam([11.0, 20.0, 30.0], 0.1, 60.0), true).unwrap();
        let m = curr_to_prev_view(&b, &a);
        let p_b = [2.0f32, -1.0, -5.0, 1.0];
        let mut p_a = [0.0f32; 4];
        for c in 0..4 {
            p_a[c] = (0..4).map(|r| p_b[r] * m[r][c]).sum();
        }
        let world: [f64; 4] = std::array::from_fn(|c| (0..4).map(|r| f64::from(p_b[r]) * b.to_world[r][c]).sum());
        let expected: [f64; 4] = std::array::from_fn(|c| (0..4).map(|r| world[r] * a.from_world[r][c]).sum());
        for c in 0..4 {
            assert!((f64::from(p_a[c]) - expected[c]).abs() < 1e-4, "c={c}: {} vs {}", p_a[c], expected[c]);
        }
        assert!(!camera_cut(&b, &a));
        let far = CameraView::from_camera(&cam([20.0, 20.0, 30.0], 0.0, 60.0), true).unwrap();
        assert!(camera_cut(&far, &a));
        let zoomed = CameraView::from_camera(&cam([10.0, 20.0, 30.0], 0.0, 90.0), true).unwrap();
        assert!(camera_cut(&zoomed, &a));
    }

    #[test]
    fn parse_scale_and_denoise_size_cover_half_full_and_odd_dims() {
        assert_eq!(parse_scale(None), (Scale::Half, true));
        assert_eq!(parse_scale(Some("")), (Scale::Half, true));
        assert_eq!(parse_scale(Some("half")), (Scale::Half, true));
        assert_eq!(parse_scale(Some(" 0.5 ")), (Scale::Half, true));
        assert_eq!(parse_scale(Some("2")), (Scale::Half, true));
        assert_eq!(parse_scale(Some("full")), (Scale::Full, true));
        assert_eq!(parse_scale(Some("NATIVE")), (Scale::Full, true));
        assert_eq!(parse_scale(Some("1")), (Scale::Full, true));
        assert_eq!(parse_scale(Some("bogus")), (Scale::Half, false));

        assert_eq!(denoise_size_for([2960, 1664], Scale::Half), [1480, 832]);
        assert_eq!(denoise_size_for([2960, 1664], Scale::Full), [2960, 1664]);
        assert_eq!(denoise_size_for([1, 1], Scale::Half), [1, 1]);
        assert_eq!(denoise_size_for([1921, 1081], Scale::Half), [961, 541]);
    }

    #[test]
    fn half_res_repack_uses_stride_two_inverse_and_bilateral_fallback() {
        assert!(REPACK_SOURCE.contains("float2 hc = (float2(id.xy) + 0.5) * 0.5 - 0.5;"));
        assert!(!REPACK_SOURCE.contains("float2(denoise_w, denoise_h) / float2(width, height)"));

        let half_coord = |p: u32| -> f32 { (p as f32 + 0.5) * 0.5 - 0.5 };
        // Odd dimension 1921 -> 961: pixel 0 clamps toward 0, 1919 favors parent 959, 1920 favors 960.
        assert!((half_coord(0) - (-0.25)).abs() < 1e-6);
        assert!((half_coord(1919) - 959.25).abs() < 1e-6);
        assert!((half_coord(1920) - 959.75).abs() < 1e-6);

        // Bilateral weight + NaN/depth-edge fallback matching rayregen_repack.hlsl.
        let upsample = |px: u32, z_full: f32, den_w: i32, vals: &[f32], depths: &[f32]| -> f32 {
            let hc = half_coord(px);
            let p0 = hc.floor() as i32;
            let f = hc - p0 as f32;
            let max_h = den_w - 1;
            let sigma = (0.02 * z_full.abs()).max(1e-3);
            let mut sum = 0.0f32;
            let mut w_sum = 0.0f32;
            let mut best_dz = 1e30f32;
            let mut best = 0.0f32;
            for dx in 0..2 {
                let wx = if dx == 0 { 1.0 - f } else { f };
                let q = (p0 + dx).clamp(0, max_h) as usize;
                let c = if vals[q].is_finite() { vals[q].max(0.0) } else { 0.0 };
                let zh = depths[q];
                let dz = if zh.is_finite() { (zh - z_full).abs() } else { 1e20 };
                if dz < best_dz {
                    best_dz = dz;
                    best = c;
                }
                let w = wx * (-dz / sigma).exp();
                sum += c * w;
                w_sum += w;
            }
            if w_sum >= 1e-5 { sum / w_sum } else { best }
        };

        // Far-right odd edge blends parents 959 and 960 with 0.75 / 0.25 weights on matching depth.
        let mut vals = vec![0.0f32; 961];
        let mut depths = vec![-10.0f32; 961];
        vals[959] = 4.0;
        vals[960] = 8.0;
        assert!((upsample(1919, -10.0, 961, &vals, &depths) - 5.0).abs() < 1e-5);
        assert!((upsample(1920, -10.0, 961, &vals, &depths) - 7.0).abs() < 1e-5);

        // Hard depth discontinuity + NaN neighbor falls back to the closest depth sample.
        vals[959] = f32::NAN;
        depths[959] = -1000.0;
        depths[960] = -10.0;
        assert!((upsample(1919, -10.0, 961, &vals, &depths) - 8.0).abs() < 1e-5);
        // All samples far away (w_sum < 1e-5) picks nearest depth.
        depths[959] = -50.0;
        depths[960] = -40.0;
        assert!((upsample(1919, -10.0, 961, &vals, &depths) - 8.0).abs() < 1e-5);
    }
}
