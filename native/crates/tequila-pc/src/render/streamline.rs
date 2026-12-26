//! NVIDIA's Streamline (`sl.interposer.dll` and its plugins): DLSS's pictures between the engine's, which it makes, shows and paces by itself, and Reflex,
//! which its frame generation wants to have through it too. From Tequila's `crates/larp-gpu/src/streamline.rs`, `slfg.rs` and `dlssfg.rs`
//! (GPL-3.0-or-later). The files are the player's: this program brings none.
//!
//! It is set up once ([`init`]), before NGX is and before the window has buffers, where its files are and the card, the driver and Windows have DLSS's
//! frame generation. The device and the queues stay the system's ("manual hooking"); what makes the window's buffers is put into its hands
//! ([`upgrade_factory`]), and they are its own then: every present goes through it, and it shows what it made before the picture it was given. Where it
//! is not set up nothing here is at work: Reflex is the driver's ([`super::reflex`]), and DLSS's pictures are made through NGX ([`super::dlssg`]) and
//! shown by a thread of ours.
//!
//! What it wants to know of a frame goes by the number in the frame's Reflex markers. The present tells it (`screen_streamline.rs`), in this order: the
//! camera ([`set_constants`]); the depth, the movements and the picture without the interface ([`tag`]), which it copies in our list right there; how
//! many pictures are to be made ([`dlssg`]). Behind the present it says what came of it ([`dlssg_state`]).
//!
//! The files are looked for in the folder `LARP_STREAMLINE_DIR` names; in `streamline` beside the program, and beside the folder of the program (the
//! launcher keeps this one in a folder of its own, below the one Streamline's lies in); and where `darner get-dlss` puts them. It sets NGX up with the
//! folders it is given, and NGX looks for its models in no others from then on: it gets those of [`super::nvidia_files`] too, behind its own.
//!
//! * `LARP_NATIVE_STREAMLINE=0`: there is nothing of this.
//! * `LARP_SL_ON_DEMAND=1`: the window's buffers are Streamline's only while DLSS's pictures are asked for ([`takes_window`]).
//! * `LARP_SL_BUFFERS`: how many those are, 2 (without it) to 8.
//! * `LARP_SL_REFLEX_MARKERS_OPT=1`: the driver goes by the markers too while nothing is generated.
//! * `LARP_FG_ONLY_GENERATED=1`: the engine's own pictures are not shown, to look at the others.
use std::ffi::{CStr, OsStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_STATE_COMMON, ID3D12Device, ID3D12GraphicsCommandList7, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::IDXGIFactory2;
use windows::core::Interface;

use super::dlss_inputs::{says, unless_off};
use super::generate::{MOST, Said, View, single};

// ---- The library's structures, by the headers of version 2.14.16 ----------------------------------------------------------------------------

const SDK_VERSION: u64 = (2 << 48) | (14 << 32) | (16 << 16) | 0xfedc;

const FEATURE_REFLEX: u32 = 3;
const FEATURE_PCL: u32 = 4;
const FEATURE_DLSS_G: u32 = 1000;

/// `PreferenceFlags`.
const DISABLE_CL_STATE_TRACKING: u64 = 1 << 0;
const USE_MANUAL_HOOKING: u64 = 1 << 2;
/// Without it no texture can be named by its frame's number.
const USE_FRAME_BASED_RESOURCE_TAGGING: u64 = 1 << 7;
const DISABLE_DEBUG_TEXT: u64 = 1 << 8;

const RESULT_OK: i32 = 0;
/// `eWarnOutOfVRAM`: what was asked for is done all the same.
const RESULT_WARN_OUT_OF_VRAM: i32 = 39;

/// Whether DLSS's part of it did what it was told. (A card with little memory left warns at every call: taken for a failure, it turned off what worked.)
const fn dlssg_result_ok(result: i32) -> bool {
    result == RESULT_OK || result == RESULT_WARN_OUT_OF_VRAM
}

const BUFFER_DEPTH: u32 = 0;
const BUFFER_MOTION_VECTORS: u32 = 1;
const BUFFER_HUDLESS: u32 = 2;
/// `kBufferTypeBidirectionalDistortionField`.
const BUFFER_DISTORTION: u32 = 50;
/// The window's own: only which part of it the picture has.
const BUFFER_BACKBUFFER: u32 = 53;

/// `eOnlyValidNow`: it copies the texture in the list it is tagged in.
const ONLY_VALID_NOW: u32 = 0;

/// `DLSSGFlags`.
const SHOW_ONLY_GENERATED: u32 = 1 << 0;
const RETAIN_RESOURCES_WHEN_OFF: u32 = 1 << 3;

const INVALID_FLOAT: f32 = f32::MAX;
/// What the header has for [`depth_separation`].
const DEPTH_SEPARATION: f32 = 40.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `sl::BaseStructure`.
#[repr(C)]
struct Base {
    next: *mut c_void,
    kind: Guid,
    version: usize,
}

impl Base {
    const fn new(kind: Guid, version: usize) -> Self {
        Base { next: std::ptr::null_mut(), kind, version }
    }
}

#[repr(C)]
struct Preferences {
    base: Base,
    show_console: bool,
    log_level: u32,
    paths_to_plugins: *const *const u16,
    num_paths_to_plugins: u32,
    path_to_logs_and_data: *const u16,
    allocate_callback: *const c_void,
    release_callback: *const c_void,
    log_message_callback: Option<unsafe extern "C" fn(u32, *const c_char)>,
    flags: u64,
    features_to_load: *const u32,
    num_features_to_load: u32,
    application_id: u32,
    engine: u32,
    engine_version: *const c_char,
    project_id: *const c_char,
    render_api: u32,
}

#[repr(C)]
struct AdapterInfo {
    base: Base,
    device_luid: *mut u8,
    device_luid_size_in_bytes: u32,
    vk_physical_device: *mut c_void,
}

#[repr(C)]
struct Viewport {
    base: Base,
    value: u32,
}

/// A part of a texture.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct Extent {
    pub(super) top: u32,
    pub(super) left: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

#[repr(C)]
struct Resource {
    base: Base,
    kind: u8,
    native: *mut c_void,
    memory: *mut c_void,
    view: *mut c_void,
    state: u32,
    width: u32,
    height: u32,
    native_format: u32,
    mip_levels: u32,
    array_layers: u32,
    gpu_virtual_address: u64,
    flags: u32,
    usage: u32,
    internal_flags: u16,
    reserved: u16,
}

#[repr(C)]
struct ResourceTag {
    base: Base,
    resource: *mut Resource,
    kind: u32,
    lifecycle: u32,
    extent: Extent,
}

/// `sl::Constants` (version 2). Matrices are row by row, and know nothing of the jitter.
#[repr(C)]
pub(super) struct Constants {
    base: Base,
    view_to_clip: [[f32; 4]; 4],
    clip_to_view: [[f32; 4]; 4],
    clip_to_lens_clip: [[f32; 4]; 4],
    clip_to_prev_clip: [[f32; 4]; 4],
    prev_clip_to_clip: [[f32; 4]; 4],
    /// In pixels as drawn.
    jitter: [f32; 2],
    /// Makes parts of the picture's width and height of the movements.
    mvec_scale: [f32; 2],
    pinhole_offset: [f32; 2],
    position: [f32; 3],
    up: [f32; 3],
    right: [f32; 3],
    forward: [f32; 3],
    near: f32,
    far: f32,
    /// From top to bottom, in radians.
    fov: f32,
    aspect: f32,
    motion_vectors_invalid_value: f32,
    depth_inverted: u8,
    camera_motion_included: u8,
    motion_vectors_3d: u8,
    reset: u8,
    orthographic: u8,
    motion_vectors_dilated: u8,
    motion_vectors_jittered: u8,
    min_relative_linear_depth_object_separation: f32,
}

const IDENTITY: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

impl Default for Constants {
    fn default() -> Self {
        Constants {
            base: Base::new(Guid(0xdcd35ad7, 0x4e4a, 0x4bad, [0xa9, 0x0c, 0xe0, 0xc4, 0x9e, 0xb2, 0x3a, 0xfe]), 2),
            view_to_clip: IDENTITY,
            clip_to_view: IDENTITY,
            clip_to_lens_clip: IDENTITY,
            clip_to_prev_clip: IDENTITY,
            prev_clip_to_clip: IDENTITY,
            jitter: [0.0; 2],
            mvec_scale: [1.0; 2],
            pinhole_offset: [0.0; 2],
            position: [0.0; 3],
            up: [0.0, 1.0, 0.0],
            right: [1.0, 0.0, 0.0],
            forward: [0.0, 0.0, 1.0],
            near: INVALID_FLOAT,
            far: INVALID_FLOAT,
            fov: INVALID_FLOAT,
            aspect: INVALID_FLOAT,
            motion_vectors_invalid_value: INVALID_FLOAT,
            depth_inverted: 0,
            camera_motion_included: 1,
            motion_vectors_3d: 0,
            reset: 0,
            orthographic: 0,
            motion_vectors_dilated: 0,
            motion_vectors_jittered: 0,
            min_relative_linear_depth_object_separation: DEPTH_SEPARATION,
        }
    }
}

/// `sl::DLSSGOptions` (version 5).
#[repr(C)]
struct DlssgOptions {
    base: Base,
    mode: u32,
    num_frames_to_generate: u32,
    flags: u32,
    dynamic_res_width: u32,
    dynamic_res_height: u32,
    num_back_buffers: u32,
    mvec_depth_width: u32,
    mvec_depth_height: u32,
    color_width: u32,
    color_height: u32,
    color_buffer_format: u32,
    mvec_buffer_format: u32,
    depth_buffer_format: u32,
    hudless_buffer_format: u32,
    ui_buffer_format: u32,
    on_error_callback: *const c_void,
    reserved15: u8,
    queue_parallelism_mode: u32,
    enable_user_interface_recomposition: u8,
    dynamic_target_frame_rate: f32,
}

/// `sl::DLSSGState` (version 4).
#[repr(C)]
struct DlssgState {
    base: Base,
    estimated_vram_usage_in_bytes: u64,
    status: u32,
    min_width_or_height: u32,
    num_frames_actually_presented: u32,
    num_frames_to_generate_max: u32,
    reserved4: u8,
    is_vsync_support_available: u8,
    inputs_processing_completion_fence: *mut c_void,
    last_present_inputs_processing_completion_fence_value: u64,
    is_dynamic_mfg_supported: u8,
}

#[repr(C)]
struct ReflexOptions {
    base: Base,
    mode: u32,
    frame_limit_us: u32,
    use_markers_to_optimize: bool,
    virtual_key: u16,
    id_thread: u32,
}

const _: () = {
    assert!(size_of::<Base>() == 32);
    assert!(size_of::<Preferences>() == 144);
    assert!(size_of::<Viewport>() == 40);
    assert!(size_of::<AdapterInfo>() == 56);
    assert!(size_of::<Resource>() == 112);
    assert!(size_of::<ResourceTag>() == 64);
    assert!(size_of::<Constants>() == 456);
    assert!(size_of::<DlssgOptions>() == 120);
    assert!(size_of::<DlssgState>() == 88);
    assert!(size_of::<ReflexOptions>() == 48);
};

/// What it knows a frame by.
type Token = *const c_void;

type Init = unsafe extern "C" fn(*const Preferences, u64) -> i32;
type Shutdown = unsafe extern "C" fn() -> i32;
type Supported = unsafe extern "C" fn(u32, *const AdapterInfo) -> i32;
type SetDevice = unsafe extern "C" fn(*mut c_void) -> i32;
type FeatureFunction = unsafe extern "C" fn(u32, *const c_char, *mut *mut c_void) -> i32;

struct Api {
    upgrade_interface: unsafe extern "C" fn(*mut *mut c_void) -> i32,
    new_frame_token: unsafe extern "C" fn(*mut Token, *const u32) -> i32,
    set_constants: unsafe extern "C" fn(*const Constants, Token, *const Viewport) -> i32,
    set_tag_for_frame: unsafe extern "C" fn(Token, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32,
    free_resources: unsafe extern "C" fn(u32, *const Viewport) -> i32,
    dlssg_set_options: unsafe extern "C" fn(*const Viewport, *const DlssgOptions) -> i32,
    dlssg_get_state: unsafe extern "C" fn(*const Viewport, *mut DlssgState, *const DlssgOptions) -> i32,
    reflex_set_options: unsafe extern "C" fn(*const ReflexOptions) -> i32,
    reflex_sleep: unsafe extern "C" fn(Token) -> i32,
    pcl_set_marker: unsafe extern "C" fn(u32, Token) -> i32,
}

/// # Safety
/// `F` is a function pointer of the signature of what lies at `at`.
unsafe fn function_at<F: Copy>(at: *mut c_void) -> F {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: the caller's; both are one address.
    unsafe { std::mem::transmute_copy(&at) }
}

// ---- Whether it is there --------------------------------------------------------------------------------------------------------------------

static API: OnceLock<Result<Api, String>> = OnceLock::new();
/// It was set up and is of no use: everything goes on as if it were not there.
static LEFT: AtomicBool = AtomicBool::new(false);
/// The window's buffers are its own now.
static WINDOW: AtomicBool = AtomicBool::new(false);

/// Also where it is left alone: it still has to give back what it has.
fn set_up() -> Option<&'static Api> {
    API.get()?.as_ref().ok()
}

fn api() -> Option<&'static Api> {
    set_up().filter(|_| !LEFT.load(Relaxed))
}

/// Whether it is set up: Reflex goes through it, it makes DLSS's pictures, and the window's buffers can be its own.
pub(super) fn active() -> bool {
    api().is_some()
}

/// Sets it up for the renderer's device: before NGX is, and before the window has buffers.
pub(super) fn init(device: &ID3D12Device) {
    let found = API.get_or_init(|| if says("LARP_NATIVE_STREAMLINE") { load(device) } else { Err("LARP_NATIVE_STREAMLINE turns it off".into()) });
    match found {
        Ok(_) if on_demand() => tracing::info!("Streamline: ready; DLSS's generated pictures and Reflex go through it, the window only while those are asked for (LARP_SL_ON_DEMAND)"),
        Ok(_) => tracing::info!("Streamline: ready; DLSS's generated pictures, Reflex and the window go through it"),
        Err(why) => tracing::info!("Streamline: not set up ({why}); DLSS's generated pictures are made through NGX, and Reflex is the driver's own"),
    }
}

/// It does not do what it is there for: NGX and the driver are asked from here on.
pub(super) fn leave(why: &str) {
    if active() && !LEFT.swap(true, Relaxed) {
        tracing::warn!("Streamline: left alone until the next start: {why}; DLSS's generated pictures are made through NGX, and Reflex is the driver's own");
    }
}

/// `LARP_SL_ON_DEMAND=1`. With nothing generated each picture still goes into a texture of Streamline's first and from there, in a queue of its own that
/// ours is held in step with, to the screen (DLSS-G's guide, 18, has the window's buffers made anew at each change for that).
fn on_demand() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::screen::on("LARP_SL_ON_DEMAND"))
}

/// Whether the window's buffers are to be its own. `asked`: DLSS's pictures are asked for.
pub(super) fn takes_window(asked: bool) -> bool {
    active() && (asked || !on_demand())
}

/// Whether they are.
pub(super) fn has_window() -> bool {
    WINDOW.load(Relaxed)
}

/// Said by the screen when they are made, or go.
pub(super) fn window_is(its: bool) {
    WINDOW.store(its, Relaxed);
}

/// How many buffers a window of its own has. With two an RTX 50's flip metering engages.
pub(super) fn buffers() -> u32 {
    static COUNT: OnceLock<u32> = OnceLock::new();
    *COUNT.get_or_init(|| std::env::var("LARP_SL_BUFFERS").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(2).clamp(2, 8))
}

/// See [`SHOW_ONLY_GENERATED`].
pub(super) fn only_generated() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::screen::on("LARP_FG_ONLY_GENERATED"))
}

// ---- Setting it up --------------------------------------------------------------------------------------------------------------------------

const LIBRARY: &str = "sl.interposer.dll";

/// Where its files may lie, in the order the folders count. `program`: the folder of this program.
fn places(named: Option<PathBuf>, program: Option<&Path>, home: Option<PathBuf>) -> Vec<PathBuf> {
    let beside = |folder: &Path| folder.join("streamline");
    let fetched = home.map(|h| h.join("nvidia-sdk").join("Streamline").join("bin").join("x64"));
    [named, program.map(beside), program.and_then(Path::parent).map(beside), fetched].into_iter().flatten().collect()
}

/// The folder of its files.
fn folder() -> Result<PathBuf, String> {
    let of = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let program = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from));
    let all = places(of("LARP_STREAMLINE_DIR"), program.as_deref(), of("TEQUILA_HOME"));
    let found = all.iter().find(|f| f.join(LIBRARY).is_file()).ok_or_else(|| format!("no {LIBRARY} in any of {all:?}"))?;
    std::path::absolute(found).map_err(|e| format!("{}: {e}", found.display()))
}

/// What it is given to look for files in: its own folder, where it takes its plugins from, and those of NGX's models, each once.
fn searched(own: PathBuf, models: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut all = vec![own];
    for folder in models {
        let folder = std::path::absolute(&folder).unwrap_or(folder);
        if !all.iter().any(|f| f.as_os_str().eq_ignore_ascii_case(&folder)) {
            all.push(folder);
        }
    }
    all
}

fn wide(text: &OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    text.encode_wide().chain([0]).collect()
}

unsafe extern "C" fn log_message(kind: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    // SAFETY: a text with an end, for as long as the call takes.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = text.trim_end();
    match kind {
        2 => tracing::error!("Streamline: {text}"),
        1 => tracing::warn!("Streamline: {text}"),
        _ => tracing::debug!("Streamline: {text}"),
    }
}

/// Where NGX keeps the models it fetched: where the driver says, else where it does by itself.
fn ngx_cache() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let (key, value) = (wide(OsStr::new(r"SOFTWARE\NVIDIA Corporation\Global\NGXCore")), wide(OsStr::new("OTACachePath")));
    let (mut text, mut bytes) = (vec![0u16; 1024], 2048u32);
    // SAFETY: texts with an end, and room for so many bytes.
    let said = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
    let end = text.iter().position(|&c| c == 0).filter(|&end| said == 0 && end > 0);
    end.map(|end| PathBuf::from(String::from_utf16_lossy(&text[..end])))
        .or_else(|| std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("NVIDIA").join("NGX").join("models")))
}

/// It looks for each plugin's newer self in that folder. Where Windows refuses to say what is there, the plugin stays half set up and the library falls
/// over. A folder that is not there is as it should be: then the next one above it counts. (After timorjay, VODKA #979.)
fn check_ngx_path(path: &Path, mut resolve: impl FnMut(&Path) -> std::io::Result<PathBuf>) -> Result<(), String> {
    use std::io::ErrorKind::{NotFound, PermissionDenied};
    for folder in path.ancestors() {
        match resolve(folder) {
            Err(e) if e.kind() == NotFound => {}
            Err(e) if e.kind() == PermissionDenied => return Err(format!("Windows refuses NVIDIA's folder of NGX models, {} ({e})", folder.display())),
            _ => break,
        }
    }
    Ok(())
}

/// Why there is no frame generation of DLSS's, by the number it answers.
fn support_error(result: i32) -> String {
    let advice = match result {
        2 => "the driver is too old for it",
        3 => "Windows is too old for it",
        4 => "hardware-accelerated GPU scheduling is off in Windows' settings",
        6 => "no card here has it",
        7 => "this card has none",
        _ => "its lines in the log may say more",
    };
    format!("slIsFeatureSupported says {result}: {advice}")
}

pub(super) type GetProcAddressFn = unsafe extern "system" fn(windows_sys::Win32::Foundation::HMODULE, *const u8) -> windows_sys::Win32::Foundation::FARPROC;

/// Returns the end RVA across all PE sections in `head`, or `None` if headers
/// are malformed or truncated. Keeps `.pcdata` import tables reachable even if
/// `OptionalHeader.SizeOfImage` was temporarily shrunk for a mod scanner.
fn pe_sections_end(head: &[u8]) -> Option<usize> {
    if head.len() < 0x40 || &head[..2] != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes(head.get(0x3c..0x40)?.try_into().ok()?) as usize;
    if head.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    let file = pe.checked_add(4)?;
    let num_sections = usize::from(u16::from_le_bytes(head.get(file + 2..file + 4)?.try_into().ok()?));
    let opt_size = usize::from(u16::from_le_bytes(head.get(file + 16..file + 18)?.try_into().ok()?));
    let table = file.checked_add(20)?.checked_add(opt_size)?;
    let mut end = 0usize;
    for i in 0..num_sections {
        let entry = table.checked_add(i.checked_mul(40)?)?;
        let sec = head.get(entry..entry + 40)?;
        let vsize = u32::from_le_bytes(sec[8..12].try_into().ok()?) as usize;
        let va = u32::from_le_bytes(sec[12..16].try_into().ok()?) as usize;
        let rsize = u32::from_le_bytes(sec[16..20].try_into().ok()?) as usize;
        if let Some(sec_end) = va.checked_add(vsize.max(rsize)) {
            end = end.max(sec_end);
        }
    }
    (end > 0).then_some(end)
}

/// Walks a mapped PE32+ image's import directory looking for `symbol` imported
/// from `kernel32.dll` or `api-ms-win-core-libraryloader-*.dll`, returning the
/// current function pointer stored in its IAT slot.
///
/// # Safety
/// `base` must point to at least `max_size` readable bytes of a mapped PE image.
unsafe fn find_iat_import(base: usize, max_size: usize, symbol: &str) -> Option<usize> {
    let read_at = |rva: usize, len: usize| -> Option<&[u8]> {
        let end = rva.checked_add(len)?;
        (end <= max_size).then(|| {
            // SAFETY: caller guarantees `base..base + max_size` is readable.
            unsafe { std::slice::from_raw_parts((base + rva) as *const u8, len) }
        })
    };
    let u16_at = |rva: usize| read_at(rva, 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |rva: usize| read_at(rva, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let u64_at = |rva: usize| read_at(rva, 8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")));
    let cstr_at = |rva: usize| -> Option<&str> {
        let mut len = 0usize;
        while len < 260 {
            let byte = read_at(rva.checked_add(len)?, 1)?[0];
            if byte == 0 {
                return std::str::from_utf8(read_at(rva, len)?).ok();
            }
            len += 1;
        }
        None
    };

    if read_at(0, 2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3c)? as usize;
    if read_at(pe, 4)? != b"PE\0\0" {
        return None;
    }
    let file = pe.checked_add(4)?;
    let opt = file.checked_add(20)?;
    let opt_size = usize::from(u16_at(file + 16)?);
    if opt_size < 128 || u16_at(opt)? != 0x020B {
        // Not PE32+ or missing data directories.
        return None;
    }
    let image_size = u32_at(opt + 56)? as usize;
    let sections_end = read_at(0, max_size.min(0x1000)).and_then(pe_sections_end).unwrap_or(image_size);
    let limit = max_size.min(image_size.max(sections_end));
    let num_dirs = u32_at(opt + 108)? as usize;
    if num_dirs <= 1 {
        return None;
    }
    let import_rva = u32_at(opt + 112 + 8)? as usize;
    let import_size = u32_at(opt + 112 + 12)? as usize;
    if import_rva == 0 || import_size < 20 || import_rva.checked_add(import_size)? > limit {
        return None;
    }
    for off in (0..=import_size - 20).step_by(20) {
        let desc = import_rva + off;
        let orig_thunk = u32_at(desc)? as usize;
        let name_rva = u32_at(desc + 12)? as usize;
        let first_thunk = u32_at(desc + 16)? as usize;
        if name_rva == 0 {
            break;
        }
        if name_rva >= limit || orig_thunk == 0 || first_thunk == 0 {
            continue;
        }
        let Some(dll) = cstr_at(name_rva) else { continue };
        let dll_lower = dll.to_ascii_lowercase();
        let is_loader_dll = dll_lower == "kernel32.dll" || dll_lower.starts_with("api-ms-win-core-libraryloader-");
        if !is_loader_dll {
            continue;
        }
        for idx in 0usize.. {
            let ilt_rva = orig_thunk.checked_add(idx.checked_mul(8)?)?;
            let iat_rva = first_thunk.checked_add(idx.checked_mul(8)?)?;
            if ilt_rva.checked_add(8)? > limit || iat_rva.checked_add(8)? > limit {
                break;
            }
            let entry = u64_at(ilt_rva)?;
            if entry == 0 {
                break;
            }
            if entry & (1u64 << 63) != 0 {
                continue;
            }
            let hint_name_rva = (entry & 0x7FFF_FFFF) as usize;
            let Some(fn_rva) = hint_name_rva.checked_add(2) else { continue };
            if fn_rva >= limit {
                continue;
            }
            if cstr_at(fn_rva) == Some(symbol) {
                let target = u64_at(iat_rva)? as usize;
                return (target != 0).then_some(target);
            }
        }
    }
    None
}

/// Resolves `GetProcAddress` through the main executable's IAT so mods like
/// MFG Unlocker that patch the main exe's `GetProcAddress` slot intercept
/// `tequila_native.dll`'s Streamline export lookups (`slInit`,
/// `slGetFeatureFunction`, `slSetTagForFrame`, etc.).
pub(super) fn main_exe_get_proc_address() -> Option<(GetProcAddressFn, bool)> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
    // SAFETY: handle of the process's own main executable; not freed.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if base == 0 {
        return None;
    }
    // Read SizeOfImage from the PE header safely.
    // SAFETY: a mapped main executable starts with at least one readable header page.
    let head = unsafe { std::slice::from_raw_parts(base as *const u8, 0x1000) };
    if head.len() < 0x40 || &head[..2] != b"MZ" {
        return None;
    }
    let pe = u32::from_le_bytes(head[0x3c..0x40].try_into().ok()?) as usize;
    let opt = pe.checked_add(24)?;
    let size_of_image = u32::from_le_bytes(head.get(opt + 56..opt + 60)?.try_into().ok()?) as usize;
    let mapped_size = size_of_image.max(pe_sections_end(head).unwrap_or(size_of_image));
    if mapped_size < 0x1000 {
        return None;
    }
    // SAFETY: valid mapped main executable with `mapped_size` bytes.
    let target = unsafe { find_iat_import(base, mapped_size, "GetProcAddress") }?;
    // Sanity-check that the resolved pointer resides in committed memory.
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: querying memory state for `target`.
    let queried = unsafe { VirtualQuery(target as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
    if queried == 0 || info.State != MEM_COMMIT {
        return None;
    }
    let direct = GetProcAddress as *const () as usize;
    // SAFETY: the IAT slot for `kernel32!GetProcAddress` holds a function with the same signature.
    let func: GetProcAddressFn = unsafe { std::mem::transmute(target) };
    Some((func, target != direct))
}

/// Returns the main executable's `GetProcAddress` IAT slot when available (so
/// mods like MFG Unlocker that hook it intercept Streamline, NGX, and NVAPI
/// export lookups from `tequila_native.dll`), falling back to direct
/// `GetProcAddress`.
pub(super) fn proc_address_fn() -> (GetProcAddressFn, Option<bool>) {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    match main_exe_get_proc_address() {
        Some((func, hooked)) => (func, Some(hooked)),
        None => (GetProcAddress as GetProcAddressFn, None),
    }
}

fn load(device: &ID3D12Device) -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let own = folder()?;
    let library = own.join(LIBRARY);
    if !super::nvidia_files::signed(&library) {
        return Err(format!("{} is not signed by anybody Windows trusts", library.display()));
    }
    if !crate::panels::f1::base::rig::on_wine()
        && let Some(cache) = ngx_cache()
    {
        check_ngx_path(&cache, Path::canonicalize)?;
    }
    let name = wide(library.as_os_str());
    // SAFETY: a whole path with an end, of a signed library. It stays.
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    if module.is_null() {
        return Err(format!("{}: {}", library.display(), std::io::Error::last_os_error()));
    }
    let (get_proc_address, routed_hooked) = proc_address_fn();
    if super::unlock::loaded() {
        match routed_hooked {
            Some(true) => tracing::info!("Streamline: resolving exports through main executable's hooked GetProcAddress IAT"),
            Some(false) => tracing::info!("Streamline: resolving exports through main executable's GetProcAddress IAT (unhooked)"),
            None => tracing::info!("Streamline: main executable GetProcAddress IAT not found; using direct GetProcAddress"),
        }
    }
    let export = |name: &CStr| {
        // SAFETY: a library that stays, a text with an end.
        unsafe { get_proc_address(module, name.as_ptr().cast()) }.map(|f| f as *mut c_void).ok_or_else(|| format!("{LIBRARY} has no {}", name.to_string_lossy()))
    };
    // Resolve all interposer exports before `slInit` (matching Classic) so hooks
    // like MFG Unlocker's `GetProcAddress` install `slGetFeatureFunction` and
    // `slSetTagForFrame` dynamic gateways prior to initialization.
    // SAFETY: the exports by their header, `sl_core_api.h`.
    let (
        begin,
        shutdown,
        supported,
        set_device,
        feature_function,
        upgrade_interface,
        new_frame_token,
        set_constants,
        set_tag_for_frame,
        free_resources,
    ): (
        Init,
        Shutdown,
        Supported,
        SetDevice,
        FeatureFunction,
        unsafe extern "C" fn(*mut *mut c_void) -> i32,
        unsafe extern "C" fn(*mut Token, *const u32) -> i32,
        unsafe extern "C" fn(*const Constants, Token, *const Viewport) -> i32,
        unsafe extern "C" fn(Token, *const Viewport, *const ResourceTag, u32, *mut c_void) -> i32,
        unsafe extern "C" fn(u32, *const Viewport) -> i32,
    ) = unsafe {
        (
            function_at(export(c"slInit")?),
            function_at(export(c"slShutdown")?),
            function_at(export(c"slIsFeatureSupported")?),
            function_at(export(c"slSetD3DDevice")?),
            function_at(export(c"slGetFeatureFunction")?),
            function_at(export(c"slUpgradeInterface")?),
            function_at(export(c"slGetNewFrameToken")?),
            function_at(export(c"slSetConstants")?),
            function_at(export(c"slSetTagForFrame")?),
            function_at(export(c"slFreeResources")?),
        )
    };
    let folders = searched(own, super::nvidia_files::folders());
    tracing::debug!("Streamline: {}; files are looked for in {folders:?}", library.display());
    // (It may look at these at any time.)
    let paths: Vec<*const u16> = folders.iter().map(|f| wide(f.as_os_str()).leak().as_ptr()).collect();
    let paths = paths.leak();
    const FEATURES: &[u32] = &[FEATURE_DLSS_G, FEATURE_REFLEX, FEATURE_PCL];
    let preferences = Preferences {
        base: Base::new(Guid(0x1ca10965, 0xbf8e, 0x432b, [0x8d, 0xa1, 0x67, 0x16, 0xd8, 0x79, 0xfb, 0x14]), 1),
        show_console: false,
        log_level: 1,
        paths_to_plugins: paths.as_ptr(),
        num_paths_to_plugins: paths.len() as u32,
        path_to_logs_and_data: std::ptr::null(),
        allocate_callback: std::ptr::null(),
        release_callback: std::ptr::null(),
        log_message_callback: Some(log_message),
        // (Nothing is fetched from anywhere: what counts is what lies in the folder.)
        flags: USE_MANUAL_HOOKING | DISABLE_CL_STATE_TRACKING | USE_FRAME_BASED_RESOURCE_TAGGING | DISABLE_DEBUG_TEXT,
        features_to_load: FEATURES.as_ptr(),
        num_features_to_load: FEATURES.len() as u32,
        application_id: 0,
        engine: 0,
        engine_version: c"1.0".as_ptr(),
        project_id: c"6f1a7c9e-2b54-4d3f-9a1e-7c2d5b8e4f31".as_ptr(),
        render_api: 1,
    };
    // SAFETY: a filled structure of the version it names; what it points to stays for good.
    let result = unsafe { begin(&preferences, SDK_VERSION) };
    if result != RESULT_OK {
        return Err(format!("it does not begin (slInit: {result})"));
    }
    let set_up = || -> Result<Api, String> {
        // SAFETY: a plain question.
        let mut luid = unsafe { device.GetAdapterLuid() };
        let card = AdapterInfo {
            base: Base::new(Guid(0x0677315f, 0xa746, 0x4492, [0x9f, 0x42, 0xcb, 0x61, 0x42, 0xc9, 0xc3, 0xd4]), 1),
            device_luid: std::ptr::from_mut(&mut luid).cast(),
            device_luid_size_in_bytes: size_of_val(&luid) as u32,
            vk_physical_device: std::ptr::null_mut(),
        };
        // SAFETY: a filled structure that lives for the call.
        let result = unsafe { supported(FEATURE_DLSS_G, &card) };
        if result != RESULT_OK {
            return Err(support_error(result));
        }
        // SAFETY: the renderer's device, which lives as long as the process.
        let result = unsafe { set_device(device.as_raw()) };
        if result != RESULT_OK {
            return Err(format!("it does not take the device (slSetD3DDevice: {result})"));
        }
        let of = |feature: u32, name: &CStr| {
            let mut at = std::ptr::null_mut();
            // SAFETY: a text with an end, and a place for the answer.
            let result = unsafe { feature_function(feature, name.as_ptr(), &mut at) };
            if result == RESULT_OK && !at.is_null() { Ok(at) } else { Err(format!("no {} ({result}): is its plugin in the folder?", name.to_string_lossy())) }
        };
        // SAFETY: the features' functions by their headers: `sl_dlss_g.h`, `sl_reflex.h`, `sl_pcl.h`.
        unsafe {
            Ok(Api {
                upgrade_interface,
                new_frame_token,
                set_constants,
                set_tag_for_frame,
                free_resources,
                dlssg_set_options: function_at(of(FEATURE_DLSS_G, c"slDLSSGSetOptions")?),
                dlssg_get_state: function_at(of(FEATURE_DLSS_G, c"slDLSSGGetState")?),
                reflex_set_options: function_at(of(FEATURE_REFLEX, c"slReflexSetOptions")?),
                reflex_sleep: function_at(of(FEATURE_REFLEX, c"slReflexSleep")?),
                pcl_set_marker: function_at(of(FEATURE_PCL, c"slPCLSetMarker")?),
            })
        }
    };
    let api = set_up();
    if api.is_err() {
        // SAFETY: it has begun, and nobody has anything of it.
        unsafe { shutdown() };
    }
    api
}

/// What makes the window's buffers, in Streamline's hands: those it makes are Streamline's. None: it refuses.
pub(super) fn upgrade_factory(factory: &IDXGIFactory2) -> Option<IDXGIFactory2> {
    let api = api()?;
    // (Whatever comes back has this reference.)
    let mut raw = factory.clone().into_raw();
    // SAFETY: a live factory with a reference of its own.
    let result = unsafe { (api.upgrade_interface)(&mut raw) };
    // SAFETY: its own in the factory's place, else the factory; either has the reference.
    let upgraded = unsafe { IDXGIFactory2::from_raw(raw) };
    said("slUpgradeInterface", result);
    (result == RESULT_OK).then_some(upgraded)
}

/// Results that are none to be glad of. The log has each once.
fn said(call: &'static str, result: i32) {
    static SAID: Mutex<Vec<(&str, i32)>> = Mutex::new(Vec::new());
    if result == RESULT_OK {
        return;
    }
    let mut seen = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if !seen.contains(&(call, result)) {
        seen.push((call, result));
        tracing::warn!("Streamline: {call} says {result} (sl_result.h)");
    }
}

// ---- Reflex ---------------------------------------------------------------------------------------------------------------------------------

/// What it knows frame `frame` by: the same for each who asks.
fn token(api: &Api, frame: u64) -> Option<Token> {
    let index = (frame as u32).max(1);
    let mut token: Token = std::ptr::null();
    // SAFETY: a place for the answer, and the number.
    let result = unsafe { (api.new_frame_token)(&mut token, &index) };
    said("slGetNewFrameToken", result);
    (result == RESULT_OK && !token.is_null()).then_some(token)
}

fn parse_markers_opt(value: Option<&str>) -> bool {
    value.is_some_and(|v| ["1", "on", "true"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)))
}

/// `LARP_SL_REFLEX_MARKERS_OPT`. (Off, as the library has it by itself. With it the driver follows the engine's ticks, and pictures between the engine's
/// were held with those: never with generated ones. After VODKA v0.8.0 #4108, GPL-3.0-or-later.)
fn markers_to_optimize() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_markers_opt(std::env::var("LARP_SL_REFLEX_MARKERS_OPT").ok().as_deref()))
}

/// `limits`: what `LARP_REFLEX_FRAME_LIMIT` says; `fg`: DLSS makes pictures between the engine's.
fn reflex_options(mode: u32, interval_us: u32, limits: Option<&str>, fg: bool, markers_opt: bool) -> ReflexOptions {
    ReflexOptions {
        base: Base::new(Guid(0xf03af81a, 0x6d0b, 0x4902, [0xa6, 0x51, 0xc4, 0x96, 0x5e, 0x21, 0x54, 0x34]), 1),
        mode,
        frame_limit_us: if mode == 0 || !unless_off(limits) { 0 } else { interval_us },
        use_markers_to_optimize: markers_opt && !fg,
        virtual_key: 0,
        id_thread: 0,
    }
}

/// The low latency mode (0 off, 1 on, 2 on with boost), and the shortest frame the driver lets through (0: any). It counts the pictures shown, so with
/// generated ones there is to be none ([`super::reflex`] gives none by itself). Whether it took them.
pub(super) fn reflex_mode_with_limit(mode: u32, interval_us: u32, fg: bool) -> bool {
    let Some(api) = api() else { return false };
    let limits = std::env::var("LARP_REFLEX_FRAME_LIMIT").ok();
    let options = reflex_options(mode, interval_us, limits.as_deref(), fg, markers_to_optimize());
    // SAFETY: a filled structure that lives for the call.
    let result = unsafe { (api.reflex_set_options)(&options) };
    said("slReflexSetOptions", result);
    result == RESULT_OK
}

/// The sleep before the tick that makes frame `frame`.
pub(super) fn reflex_sleep(frame: u64) -> bool {
    let Some((api, token)) = api().and_then(|api| Some((api, token(api, frame)?))) else { return false };
    // SAFETY: a token of its own.
    let result = unsafe { (api.reflex_sleep)(token) };
    said("slReflexSleep", result);
    result == RESULT_OK
}

/// A marker of frame `frame` (`PCLMarker`: from 0, its simulation begins, to 5, its present is over).
pub(super) fn marker(kind: u32, frame: u64) -> bool {
    let Some((api, token)) = api().and_then(|api| Some((api, token(api, frame)?))) else { return false };
    // SAFETY: one of its markers, and a token of its own.
    let result = unsafe { (api.pcl_set_marker)(kind, token) };
    said("slPCLSetMarker", result);
    result == RESULT_OK
}

// ---- What it is told of a frame --------------------------------------------------------------------------------------------------------------

/// There is one picture, and one window.
fn viewport() -> Viewport {
    Viewport { base: Base::new(Guid(0x171b6435, 0x9b3c, 0x4fc8, [0x99, 0x94, 0xfb, 0xe5, 0x25, 0x69, 0xaa, 0xa4]), 1), value: 0 }
}

/// `LARP_FG_DEPTH_SEPARATION`: how much farther one thing has to be than another to be told from it.
fn depth_separation() -> f32 {
    static SAID: OnceLock<f32> = OnceLock::new();
    let said = || std::env::var("LARP_FG_DEPTH_SEPARATION").ok()?.trim().parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0);
    *SAID.get_or_init(|| said().unwrap_or(DEPTH_SEPARATION))
}

impl Constants {
    /// For a frame of which the engine `said` so much, seen from `view`. `earlier`: the camera of the frame before; none: nothing is made between the two.
    pub(super) fn of(said: &Said, view: &View, earlier: Option<&View>) -> Constants {
        static TOLD: AtomicBool = AtomicBool::new(false);
        let all = Self::with(said, view, earlier, super::dlssg::projection_camera(), depth_separation());
        if !TOLD.swap(true, Relaxed) {
            let Said { render, vectors_size, vectors_scale, vectors_jittered, inverted, .. } = said;
            tracing::info!(
                "Streamline: a frame is drawn at {render:?}; its movements lie in {vectors_size:?} and are times {vectors_scale:?} in pixels, times {:?} in parts of \
                 the picture (with the jitter: {vectors_jittered}); its depth is inverted: {inverted}",
                all.mvec_scale
            );
        }
        all
    }

    /// `projection`: `LARP_FG_CAMERA=projection`, by which the camera stands nowhere and never moves.
    fn with(said: &Said, view: &View, earlier: Option<&View>, projection: bool, separation: f32) -> Constants {
        let before = earlier.unwrap_or(view);
        let (to_before, from_before) = if projection { (IDENTITY, IDENTITY) } else { (single(&view.to(before)), single(&before.to(view))) };
        // (It looks down its third axis the other way.)
        let [right, up, forward, position] =
            if projection { [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0; 3]] } else { view.axes() };
        // (The engine's scale makes pixels of their texture of them.)
        let or_one = |v: f32| if v == 0.0 { 1.0 } else { v };
        Constants {
            view_to_clip: single(&view.to_clip),
            clip_to_view: single(&view.from_clip),
            clip_to_prev_clip: to_before,
            prev_clip_to_clip: from_before,
            jitter: said.jitter,
            mvec_scale: [0, 1].map(|i| or_one(said.vectors_scale[i]) / said.vectors_size[i].max(1) as f32),
            position,
            up,
            right,
            forward,
            near: view.near,
            far: view.far,
            fov: view.fov,
            aspect: view.aspect,
            depth_inverted: said.inverted.into(),
            reset: earlier.is_none().into(),
            motion_vectors_jittered: said.vectors_jittered.into(),
            min_relative_linear_depth_object_separation: separation,
            ..Default::default()
        }
    }
}

/// The camera of frame `frame`, and how its depth and its movements are to be read. Once for each.
pub(super) fn set_constants(frame: u64, constants: &Constants) -> bool {
    let Some((api, token)) = api().and_then(|api| Some((api, token(api, frame)?))) else { return false };
    let viewport = viewport();
    // SAFETY: filled structures that live for the call, and a token of its own.
    let result = unsafe { (api.set_constants)(constants, token, &viewport) };
    said("slSetConstants", result);
    result == RESULT_OK
}

/// A texture of ours at home ([`super::generate::Lie::Home`]), and the part of it the frame has.
///
/// It is copied behind barriers of the old kind, which may follow ours only where a texture lies as `COMMON` (the specification of the new ones, "Interop
/// with legacy ResourceBarrier"): what is read by shaders ([`super::generate::Lie::Read`]) is no state of theirs, for all that its name says.
#[derive(Clone, Copy)]
pub(super) struct Tag<'a> {
    pub(super) texture: &'a ID3D12Resource,
    pub(super) extent: Extent,
}

/// Whether a texture so large has such a part, and that is one.
const fn extent_fits(width: u64, height: u32, extent: Extent) -> bool {
    extent.width != 0
        && extent.height != 0
        && extent.left as u64 + extent.width as u64 <= width
        && extent.top as u64 + extent.height as u64 <= height as u64
}

impl Tag<'_> {
    fn fits(&self) -> bool {
        // SAFETY: a plain question about a live texture.
        let desc = unsafe { self.texture.GetDesc() };
        extent_fits(desc.Width, desc.Height, self.extent)
    }

    fn resource(&self) -> Resource {
        // SAFETY: as above.
        let desc = unsafe { self.texture.GetDesc() };
        Resource {
            base: Base::new(Guid(0x3a9d70cf, 0x2418, 0x4b72, [0x83, 0x91, 0x13, 0xf8, 0x72, 0x1c, 0x72, 0x61]), 1),
            kind: 0,
            native: self.texture.as_raw(),
            memory: std::ptr::null_mut(),
            view: std::ptr::null_mut(),
            state: D3D12_RESOURCE_STATE_COMMON.0 as u32,
            width: desc.Width as u32,
            height: desc.Height,
            native_format: desc.Format.0 as u32,
            mip_levels: desc.MipLevels.into(),
            array_layers: desc.DepthOrArraySize.into(),
            gpu_virtual_address: 0,
            flags: desc.Flags.0 as u32,
            usage: 0,
            internal_flags: 0,
            reserved: 0,
        }
    }
}

/// What a frame's pictures are made of.
pub(super) struct Tags<'a> {
    pub(super) depth: Tag<'a>,
    pub(super) vectors: Tag<'a>,
    /// The picture as the window shows it, but without what lies over it.
    pub(super) hudless: Option<Tag<'a>>,
    /// How the picture was turned after it was drawn ([`super::warp`]).
    pub(super) distortion: Option<Tag<'a>>,
    /// The part of the window's buffer the picture has, where that is not all of it. The rest is shown as it is.
    pub(super) window: Option<Extent>,
}

/// Tells it what frame `frame`'s pictures are made of. It copies each texture in `list` right here, and they are at home again then: nothing that is done
/// with them behind that counts. False: the frame goes without any of it. (Of those that need not be, one that does not fit is left out.)
///
/// # Safety
/// `list` is open and goes to the card before the frame's present; the textures live until it has run.
pub(super) unsafe fn tag(frame: u64, list: &ID3D12GraphicsCommandList7, of: &Tags) -> bool {
    let Some((api, token)) = api().and_then(|api| Some((api, token(api, frame)?))) else { return false };
    if !of.depth.fits() || !of.vectors.fits() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!("Streamline: a frame's depth or movements are larger than their texture: {:?}, {:?}; such frames go without", of.depth.extent, of.vectors.extent);
        }
        return false;
    }
    let mut resources: Vec<(Resource, u32, Extent)> = [
        (Some(of.depth), BUFFER_DEPTH),
        (Some(of.vectors), BUFFER_MOTION_VECTORS),
        (of.hudless.filter(Tag::fits), BUFFER_HUDLESS),
        (of.distortion.filter(Tag::fits), BUFFER_DISTORTION),
    ]
    .into_iter()
    .filter_map(|(tag, kind)| tag.map(|tag| (tag.resource(), kind, tag.extent)))
    .collect();
    let one = |resource: *mut Resource, kind, extent| ResourceTag {
        base: Base::new(Guid(0x4c6a5aad, 0xb445, 0x496c, [0x87, 0xff, 0x1a, 0xf3, 0x84, 0x5b, 0xe6, 0x53]), 1),
        resource,
        kind,
        lifecycle: ONLY_VALID_NOW,
        extent,
    };
    // (Of the window's buffer it knows by itself which one it is.)
    let window = of.window.map(|extent| one(std::ptr::null_mut(), BUFFER_BACKBUFFER, extent));
    let tags: Vec<ResourceTag> = resources.iter_mut().map(|(resource, kind, extent)| one(resource, *kind, *extent)).chain(window).collect();
    let viewport = viewport();
    // SAFETY: filled structures that live for the call; the caller's list.
    let result = unsafe { (api.set_tag_for_frame)(token, &viewport, tags.as_ptr(), tags.len() as u32, list.as_raw()) };
    said("slSetTagForFrame", result);
    result == RESULT_OK
}

// ---- DLSS's pictures ------------------------------------------------------------------------------------------------------------------------

/// What it was told last ([`options_key`]; 0: nothing that still counts).
static GIVEN: AtomicU32 = AtomicU32::new(0);

/// (Off is off, for however many it would be.)
const fn options_key(on: bool, count: u32) -> u32 {
    if on { 1 + count } else { 1 }
}

/// It refused more than so many pictures to a frame (0: it did not).
static STEPPED_DOWN_MAX: AtomicU32 = AtomicU32::new(0);

/// So many to a frame at the most since it refused more.
pub(super) fn stepped_down_max() -> Option<u32> {
    Some(STEPPED_DOWN_MAX.load(Relaxed)).filter(|&most| most > 0)
}

/// So many it says it makes at the most (0: nobody has asked). It never becomes less: right after it was off it may say one.
static SAID_MOST: AtomicU32 = AtomicU32::new(0);

/// How many pictures to a frame there are for this card by itself, where NGX says so much of it: one at least, or it would not have been set up.
pub(super) fn offers(ngx: Result<u32, String>) -> Result<u32, String> {
    if !active() {
        return ngx;
    }
    // Skip querying `slDLSSGGetState` at init before the swapchain exists when
    // MFG Unlocker is loaded (matching Classic): calling it early triggers
    // Streamline's unsynchronized warning and latches the DLSS-G wrapper before
    // `slUpgradeInterface`.
    let held = std::env::var("LARP_MFG_STREAMLINE_MOST").ok().as_deref().map(str::trim) == Some("1");
    if !(super::unlock::loaded() && !held) {
        // (It is asked here for how many it makes, which counts from then on.)
        dlssg_state();
    }
    Ok(most(ngx.unwrap_or(1)))
}

/// How many pictures to a frame there are to ask it for, where so many were `offered` as all this began.
pub(super) fn most(offered: u32) -> u32 {
    if active() { most_of(offered, SAID_MOST.load(Relaxed), stepped_down_max()) } else { offered }
}

fn most_of(offered: u32, said: u32, refused_above: Option<u32>) -> u32 {
    offered.max(said).min(refused_above.unwrap_or(MOST)).clamp(1, MOST)
}

/// From the next present on `count` pictures are made to each of the engine's frames, or none; what it needs for them stays while it rests, so that it
/// comes back without a halt. It is told only what is new. How many it makes: fewer if it refuses so many. None: it refuses them all.
///
/// Only the thread that presents may call this.
pub(super) fn dlssg(on: bool, count: u32) -> Option<u32> {
    options(api()?, on, count)
}

fn options(api: &Api, on: bool, count: u32) -> Option<u32> {
    let first = if on { count.max(1).min(stepped_down_max().unwrap_or(MOST)) } else { count.clamp(1, MOST) };
    if GIVEN.load(Relaxed) == options_key(on, first) {
        return Some(first);
    }
    let viewport = viewport();
    for count in (1..=first).rev() {
        let options = DlssgOptions {
            base: Base::new(Guid(0xfac5f1cb, 0x2dfd, 0x4f36, [0xa1, 0xe6, 0x3a, 0x9e, 0x86, 0x52, 0x56, 0xc5]), 5),
            mode: on.into(),
            num_frames_to_generate: count,
            flags: RETAIN_RESOURCES_WHEN_OFF | if only_generated() { SHOW_ONLY_GENERATED } else { 0 },
            dynamic_res_width: 0,
            dynamic_res_height: 0,
            num_back_buffers: 0,
            mvec_depth_width: 0,
            mvec_depth_height: 0,
            color_width: 0,
            color_height: 0,
            color_buffer_format: 0,
            mvec_buffer_format: 0,
            depth_buffer_format: 0,
            hudless_buffer_format: 0,
            ui_buffer_format: 0,
            on_error_callback: std::ptr::null(),
            reserved15: 2,
            queue_parallelism_mode: 0,
            enable_user_interface_recomposition: 0,
            dynamic_target_frame_rate: 0.0,
        };
        // SAFETY: filled structures that live for the call.
        let result = unsafe { (api.dlssg_set_options)(&viewport, &options) };
        if dlssg_result_ok(result) {
            if count < first {
                STEPPED_DOWN_MAX.store(count, Relaxed);
                tracing::info!("Streamline: DLSS makes {count} pictures to a frame here at the most; {first} were asked for");
            }
            GIVEN.store(options_key(on, count), Relaxed);
            tracing::debug!("Streamline: DLSS's pictures {}, {count} to a frame ({result})", if on { "on" } else { "off" });
            return Some(count);
        }
        if !on || count == 1 {
            said("slDLSSGSetOptions", result);
            break;
        }
    }
    None
}

/// Turns DLSS's pictures off with the next present whatever it was told before, for [`dlssg`] to turn them on again with the one after that: they come
/// back after the window was behind another, or when they do not come any more. (Twice for one present it is not to be told.) How many there will be;
/// none: it refuses.
pub(super) fn dlssg_rearm(count: u32) -> Option<u32> {
    // (If it refuses, the next present tells it anew.)
    GIVEN.store(0, Relaxed);
    dlssg(false, 1)?;
    Some(count.max(1).min(stepped_down_max().unwrap_or(MOST)))
}

/// The window's buffers are about to be others, or to go: DLSS's pictures are off, for it to let go of those there are. That is what the next present is told,
/// and nothing else: what it hears twice for one it warns of.
pub(super) fn resizing() {
    if let Some(api) = set_up() {
        options(api, false, 1);
    }
}

/// Nobody asks for DLSS's pictures any more, and the card is through with the last: what it kept for them goes.
pub(super) fn free() {
    let Some(api) = set_up() else { return };
    let viewport = viewport();
    // SAFETY: a filled structure that lives for the call; the card is through with all of it, says the caller.
    let result = unsafe { (api.free_resources)(FEATURE_DLSS_G, &viewport) };
    GIVEN.store(0, Relaxed);
    // (Where it has nothing it says that something is wrong with what it was asked.)
    tracing::debug!("Streamline: what DLSS's pictures needed is given back ({result})");
}

/// Whether its pictures can be shown with the screen's refreshes: 0 nobody has asked, 1 no, 2 yes.
static VSYNC: AtomicU32 = AtomicU32::new(0);

pub(super) fn dlssg_vsync_supported() -> Option<bool> {
    match VSYNC.load(Relaxed) {
        0 => None,
        said => Some(said == 2),
    }
}

/// How DLSS's pictures stand: the status (`DLSSGStatus`; 0: all is well), how many pictures were shown since the last time it was asked, the engine's own
/// too, and how many it makes to a frame at the most.
pub(super) fn dlssg_state() -> Option<(u32, u32, u32)> {
    let api = api()?;
    let mut state = DlssgState {
        base: Base::new(Guid(0xcc8ac8e1, 0xa179, 0x44f5, [0x97, 0xfa, 0xe7, 0x41, 0x12, 0xf9, 0xbc, 0x61]), 4),
        estimated_vram_usage_in_bytes: 0,
        status: 0,
        min_width_or_height: 0,
        num_frames_actually_presented: 0,
        num_frames_to_generate_max: 0,
        reserved4: 0,
        is_vsync_support_available: 0,
        inputs_processing_completion_fence: std::ptr::null_mut(),
        last_present_inputs_processing_completion_fence_value: 0,
        is_dynamic_mfg_supported: 0,
    };
    let viewport = viewport();
    // SAFETY: filled structures that live for the call, one of them for the answer.
    let result = unsafe { (api.dlssg_get_state)(&viewport, &mut state, std::ptr::null()) };
    if !dlssg_result_ok(result) {
        said("slDLSSGGetState", result);
        return None;
    }
    if result == RESULT_WARN_OUT_OF_VRAM {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!("Streamline: the card has little memory left (slDLSSGGetState: {result}); DLSS's pictures go on");
        }
    }
    let vsync = if state.is_vsync_support_available != 0 { 2 } else { 1 };
    if VSYNC.swap(vsync, Relaxed) != vsync {
        tracing::info!(
            "Streamline: DLSS's pictures {} with V-Sync here{}",
            if vsync == 2 { "go" } else { "do not go" },
            if super::refresh::interval() != 0 { ", which is asked for" } else { "" }
        );
    }
    SAID_MOST.fetch_max(state.num_frames_to_generate_max.min(MOST), Relaxed);
    Some((state.status, state.num_frames_actually_presented, state.num_frames_to_generate_max))
}

// ---- When they stay away --------------------------------------------------------------------------------------------------------------------

/// Tells when DLSS's pictures have to be turned off and on again to come back: when the window is in front again, which leaves them off, and when only the
/// engine's own were shown for a while although nothing is wrong.
#[derive(Default)]
pub(super) struct Recovery {
    behind: bool,
    /// The window is in front again, and nobody has turned them on anew.
    pending: bool,
    /// So many presents in a row showed the engine's picture alone.
    stalls: u32,
    /// So often it was tried for nothing, and when last.
    tries: u32,
    last: Option<Instant>,
}

impl Recovery {
    const STALLS: u32 = 60;
    const BETWEEN: Duration = Duration::from_secs(2);
    /// So many tries for nothing, then a longer rest.
    const FUTILE: u32 = 3;
    const REST: Duration = Duration::from_secs(15);

    /// Whether the window is in front, at each present: whether they have to be turned on anew.
    pub(super) fn focus(&mut self, front: bool) -> bool {
        if !front {
            self.stalls = 0;
        } else if self.behind {
            (self.pending, self.tries, self.last) = (true, 0, None);
        }
        self.behind = !front;
        front && self.pending
    }

    /// They were.
    pub(super) fn rearmed(&mut self, now: Instant) {
        (self.pending, self.stalls, self.last) = (false, 0, Some(now));
    }

    /// A present goes without them because it has to.
    pub(super) fn pause(&mut self) {
        self.stalls = 0;
    }

    /// A present was to have some: whether they are to be turned off and on. `shown`: how many pictures it showed; `status`: [`dlssg_state`]'s, or
    /// [`u32::MAX`] if there was no answer.
    pub(super) fn stalled(&mut self, shown: u32, status: u32, now: Instant) -> bool {
        if self.behind || self.pending {
            self.stalls = 0;
            return false;
        }
        if shown > 1 {
            (self.stalls, self.tries) = (0, 0);
            return false;
        }
        let since = |last: Option<Instant>| last.map(|at| now.saturating_duration_since(at));
        if self.tries >= Self::FUTILE {
            if since(self.last).is_some_and(|gone| gone < Self::REST) {
                return false;
            }
            self.tries = 0;
        }
        // (A status that says what is wrong is not mended by this.)
        if status != 0 && status != u32::MAX {
            self.stalls = 0;
            return false;
        }
        self.stalls = self.stalls.saturating_add(1);
        let due = self.stalls >= Self::STALLS && since(self.last).is_none_or(|gone| gone >= Self::BETWEEN);
        if due {
            self.tries += 1;
            self.rearmed(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_folder_is_the_first_that_is_named_or_lies_near() {
        let root = std::env::temp_dir().join(format!("tequila-streamline-{}", std::process::id()));
        // (The launcher's: this program lies in a folder of its own.)
        let program = root.join("native");
        let all = || places(Some(root.join("named")), Some(&program), Some(root.join("home")));
        let expected = [root.join("named"), program.join("streamline"), root.join("streamline"), root.join(r"home\nvidia-sdk\Streamline\bin\x64")];
        assert_eq!(all(), expected);
        assert_eq!(places(None, Some(&program), None), expected[1..3]);
        assert!(places(None, None, None).is_empty());
        let found = || all().into_iter().find(|f| f.join(LIBRARY).is_file());
        assert_eq!(found(), None);
        // From the last to the first: each one that has it goes before those behind it, and one that is named and has none is passed over.
        for folder in expected.iter().rev() {
            std::fs::create_dir_all(folder).unwrap();
            assert_ne!(found().as_ref(), Some(folder));
            std::fs::write(folder.join(LIBRARY), b"x").unwrap();
            assert_eq!(found().as_ref(), Some(folder));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn its_own_folder_goes_first_and_none_is_named_twice() {
        let [own, dlss, late] = [r"C:\t\streamline", r"C:\t\dlss", r"C:\t\reflex2"].map(PathBuf::from);
        let models = vec![dlss.clone(), PathBuf::from(r"c:\T\Streamline"), PathBuf::from(r"C:\t\native\..\DLSS"), late.clone()];
        assert_eq!(searched(own.clone(), models), [own, dlss, late]);
    }

    #[test]
    fn the_driver_goes_by_the_markers_only_where_somebody_asks() {
        assert!([None, Some("0"), Some("false"), Some("off"), Some(""), Some("what")].into_iter().all(|v| !parse_markers_opt(v)));
        assert!(["1", "on", "ON", "true", " 1 "].into_iter().all(|v| parse_markers_opt(Some(v))));
    }

    #[test]
    fn with_generated_pictures_the_driver_neither_limits_nor_goes_by_the_markers() {
        let of = |mode, us, limits, fg, markers| {
            let options = reflex_options(mode, us, limits, fg, markers);
            (options.mode, options.frame_limit_us, options.use_markers_to_optimize)
        };
        for mode in [1, 2] {
            assert_eq!(of(mode, 25_000, None, false, true), (mode, 25_000, true));
            assert_eq!(of(mode, 0, None, true, true), (mode, 0, false));
            assert_eq!(of(mode, 0, None, false, false), (mode, 0, false));
            assert!(["0", " Off ", "FALSE", "no"].into_iter().all(|v| of(mode, 25_000, Some(v), false, false) == (mode, 0, false)));
        }
        assert_eq!(of(0, 25_000, Some("1"), false, false), (0, 0, false));
    }

    #[test]
    fn why_a_card_has_none_is_said_with_the_number() {
        for (result, why) in [(2, "driver"), (3, "Windows"), (4, "GPU scheduling"), (6, "no card"), (7, "this card"), (123, "log")] {
            let said = support_error(result);
            assert!(said.contains(&format!("says {result}: ")) && said.contains(why), "{said}");
            assert_eq!(said.contains("GPU scheduling"), result == 4);
        }
    }

    #[test]
    fn it_is_left_alone_only_where_windows_refuses_the_folder_of_models() {
        use std::io::ErrorKind::{Interrupted, NotFound, PermissionDenied};
        let path = Path::new(r"C:\ProgramData\NVIDIA\NGX\models");
        assert!(check_ngx_path(path, |_| Err(PermissionDenied.into())).unwrap_err().contains("NGX"));
        assert!(check_ngx_path(path, |_| Err(Interrupted.into())).is_ok());
        // (A new driver may not have made it yet.)
        assert!(check_ngx_path(path, |_| Err(NotFound.into())).is_ok());
        assert!(check_ngx_path(path, |p| Ok(p.to_owned())).is_ok());
    }

    #[test]
    fn where_that_folder_is_missing_the_one_above_it_counts() {
        use std::io::ErrorKind::{NotFound, PermissionDenied};
        let path = Path::new(r"C:\ProgramData\NVIDIA\NGX\models");
        assert!(check_ngx_path(path, |p| Err(if p == path { NotFound } else { PermissionDenied }.into())).is_err());
        let first = |p: &Path| {
            assert_eq!(p, path, "it is there: nothing above it is asked");
            Ok(p.to_owned())
        };
        assert!(check_ngx_path(path, first).is_ok());
    }

    #[test]
    fn a_frame_is_told_with_its_jitter_in_pixels_and_its_movements_in_parts_of_the_picture() {
        use super::super::generate::tests::{SAID_SMALL, view_at};
        let said = Said { jitter: [0.25, -0.375], vectors_scale: [0.0, -360.0], inverted: true, vectors_jittered: true, ..SAID_SMALL };
        let (view, before) = (view_at(1.0), view_at(0.0));
        let told = Constants::with(&said, &view, Some(&before), false, 25.0);
        assert_eq!((told.jitter, told.mvec_scale), ([0.25, -0.375], [1.0 / 640.0, -1.0]), "no scale is one");
        assert_eq!((told.view_to_clip, told.clip_to_view), (single(&view.to_clip), single(&view.from_clip)));
        assert_eq!((told.clip_to_prev_clip, told.prev_clip_to_clip), (single(&view.to(&before)), single(&before.to(&view))));
        assert_eq!([told.right, told.up, told.forward, told.position], view.axes());
        assert_eq!((told.near, told.far, told.fov, told.aspect), (view.near, view.far, view.fov, view.aspect));
        assert_eq!([told.reset, told.depth_inverted, told.motion_vectors_jittered, told.camera_motion_included, told.motion_vectors_3d], [0, 1, 1, 1, 0]);
        assert_eq!(told.min_relative_linear_depth_object_separation, 25.0);
    }

    #[test]
    fn a_frame_with_none_before_it_stands_where_it_was() {
        use super::super::generate::tests::{SAID_SMALL, view_at};
        let told = Constants::with(&SAID_SMALL, &view_at(3.0), None, false, 40.0);
        let still = |m: [[f32; 4]; 4]| m.iter().flatten().zip(IDENTITY.iter().flatten()).all(|(a, b)| (a - b).abs() < 1e-4);
        assert!(told.reset == 1 && still(told.clip_to_prev_clip) && still(told.prev_clip_to_clip));
        // By its projection alone it never moves, and that is not to begin anew.
        let told = Constants::with(&SAID_SMALL, &view_at(3.0), Some(&view_at(0.0)), true, 40.0);
        assert_eq!((told.reset, told.clip_to_prev_clip, told.prev_clip_to_clip), (0, IDENTITY, IDENTITY));
        assert_eq!([told.right, told.up, told.forward, told.position], [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0], [0.0; 3]]);
        assert_eq!(told.view_to_clip, single(&view_at(3.0).to_clip));
    }

    #[test]
    fn a_warning_of_little_memory_is_no_failure() {
        assert!([RESULT_OK, RESULT_WARN_OUT_OF_VRAM].into_iter().all(dlssg_result_ok));
        // (24: `eErrorExceptionHandler`.)
        assert!([1, 24, 38, 40].into_iter().all(|result| !dlssg_result_ok(result)));
    }

    #[test]
    fn a_part_of_a_texture_lies_within_it_and_is_not_empty() {
        let at = |left, top, width, height| Extent { top, left, width, height };
        assert!(extent_fits(1707, 960, at(0, 0, 1707, 960)));
        assert!(extent_fits(1920, 1080, at(0, 0, 1707, 960)), "what is drawn, in a larger texture");
        for wrong in [at(0, 0, 1920, 1080), at(1, 0, 1707, 960), at(0, 1, 1707, 960), at(0, 0, 0, 960), at(0, 0, 1707, 0)] {
            assert!(!extent_fits(1707, 960, wrong), "{wrong:?}");
        }
        assert!(!extent_fits(u32::MAX.into(), u32::MAX, at(u32::MAX, u32::MAX, u32::MAX, u32::MAX)));
    }

    #[test]
    fn it_hears_of_each_change_of_what_is_asked_for() {
        let off = options_key(false, 1);
        let mut keys = std::collections::HashSet::from([0, off]);
        assert_eq!(keys.len(), 2);
        assert!((1..=MOST).all(|count| keys.insert(options_key(true, count)) && options_key(false, count) == off));
    }

    #[test]
    fn as_many_as_it_says_and_no_more_than_it_took() {
        // An RTX 40 by itself; with the player's own library; one that says so only once it runs.
        assert_eq!([most_of(1, 0, None), most_of(3, 1, None), most_of(1, 3, None)], [1, 3, 3]);
        assert_eq!([most_of(3, 3, Some(1)), most_of(3, 5, Some(2)), most_of(0, 0, None), most_of(1, 5, None)], [1, 2, 1, MOST]);
    }

    #[test]
    fn without_it_nothing_is_asked_of_it() {
        assert!(!active() && !takes_window(true) && !has_window());
        assert_eq!((dlssg(true, 2), dlssg_rearm(2), dlssg_state(), dlssg_vsync_supported()), (None, None, None, None));
        assert!(!reflex_sleep(1) && !marker(0, 1) && !reflex_mode_with_limit(1, 0, false) && !set_constants(1, &Constants::default()));
        assert_eq!((most(1), offers(Ok(2)), offers(Err("none".into()))), (1, Ok(2), Err("none".into())));
        resizing();
        free();
        leave("there is none");
    }

    #[test]
    fn pictures_that_stay_away_are_turned_on_anew_but_not_for_ever() {
        let (mut r, mut now) = (Recovery::default(), Instant::now());
        for _ in 0..3 {
            assert!((0..59).all(|_| !r.stalled(1, 0, now)) && r.stalled(1, 0, now));
            now += Duration::from_secs(2);
        }
        assert!((0..100).all(|_| !r.stalled(1, 0, now)), "three were for nothing");
        now += Duration::from_secs(15);
        assert!((0..59).all(|_| !r.stalled(1, u32::MAX, now)) && r.stalled(1, u32::MAX, now));
        // What it says is wrong is not mended by it.
        now += Duration::from_secs(60);
        assert!((0..200).all(|_| !r.stalled(1, 1, now)));
    }

    #[test]
    fn they_are_turned_on_anew_when_the_window_is_in_front_again() {
        let mut r = Recovery::default();
        assert_eq!([r.focus(true), r.focus(false), r.focus(true)], [false, false, true]);
        // (The first presents then may have nothing to be made of.)
        r.pause();
        assert!(r.focus(true));
        r.rearmed(Instant::now());
        assert!(!r.focus(true));
    }

    #[test]
    fn nobody_misses_them_while_the_window_is_behind_another_or_right_after() {
        let (mut r, now) = (Recovery::default(), Instant::now());
        r.focus(false);
        assert!((0..100).all(|_| !r.stalled(1, 0, now)));
        assert!(r.focus(true));
        r.rearmed(now);
        assert!((0..60).all(|_| !r.stalled(1, 0, now)), "it was turned on just now");
        let later = now + Duration::from_secs(2);
        assert!(r.stalled(1, 0, later));
        assert!((0..59).all(|_| !r.stalled(1, 0, later)));
        assert!(!r.stalled(2, 0, later + Duration::from_secs(2)), "they are back");
        assert_eq!((r.stalls, r.tries), (0, 0));
    }

    #[test]
    fn finds_get_proc_address_in_main_exe_iat_and_rejects_bad_headers() {
        let mut pe = vec![0u8; 0x1000];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        let file = 0x84usize;
        let opt = file + 20;
        pe[file + 16..file + 18].copy_from_slice(&240u16.to_le_bytes());
        pe[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes());
        pe[opt + 56..opt + 60].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[opt + 108..opt + 112].copy_from_slice(&2u32.to_le_bytes());
        // Import directory at RVA 0x200, size 40 (1 descriptor + null terminator)
        pe[opt + 112 + 8..opt + 112 + 12].copy_from_slice(&0x200u32.to_le_bytes());
        pe[opt + 112 + 12..opt + 112 + 16].copy_from_slice(&40u32.to_le_bytes());
        // Descriptor: ILT=0x240, Name=0x280, IAT=0x260
        pe[0x200..0x204].copy_from_slice(&0x240u32.to_le_bytes());
        pe[0x20c..0x210].copy_from_slice(&0x280u32.to_le_bytes());
        pe[0x210..0x214].copy_from_slice(&0x260u32.to_le_bytes());
        // DLL name: api-ms-win-core-libraryloader-l1-2-0.dll
        let dll = b"api-ms-win-core-libraryloader-l1-2-0.dll\0";
        pe[0x280..0x280 + dll.len()].copy_from_slice(dll);
        // Hint/Name at 0x2C0
        let sym = b"\0\0GetProcAddress\0";
        pe[0x2c0..0x2c0 + sym.len()].copy_from_slice(sym);
        // ILT entry points to 0x2C0
        pe[0x240..0x248].copy_from_slice(&0x2C0u64.to_le_bytes());
        // Hooked IAT slot value
        let hooked_ptr = 0x1234_5678_9ABC_DEF0u64;
        pe[0x260..0x268].copy_from_slice(&hooked_ptr.to_le_bytes());

        // SAFETY: self-contained buffer with valid length.
        let found = unsafe { find_iat_import(pe.as_ptr() as usize, pe.len(), "GetProcAddress") };
        assert_eq!(found, Some(hooked_ptr as usize));

        // Missing symbol returns None.
        let missing = unsafe { find_iat_import(pe.as_ptr() as usize, pe.len(), "NoSuchFunc") };
        assert_eq!(missing, None);

        // Truncated / malformed buffer returns None safely.
        assert_eq!(unsafe { find_iat_import(pe.as_ptr() as usize, 16, "GetProcAddress") }, None);
        pe[0] = b'X';
        assert_eq!(unsafe { find_iat_import(pe.as_ptr() as usize, pe.len(), "GetProcAddress") }, None);
    }

    #[test]
    fn finds_get_proc_address_when_size_of_image_shrunk_below_pcdata() {
        let mut pe = vec![0u8; 0x2000];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        let file = 0x84usize;
        let opt = file + 20;
        // 1 section (.pcdata) covering 0x1000..0x2000.
        pe[file + 2..file + 4].copy_from_slice(&1u16.to_le_bytes());
        pe[file + 16..file + 18].copy_from_slice(&240u16.to_le_bytes());
        pe[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes());
        // Simulate shrunk OptionalHeader.SizeOfImage below .pcdata VA.
        pe[opt + 56..opt + 60].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[opt + 108..opt + 112].copy_from_slice(&2u32.to_le_bytes());
        // Import directory inside .pcdata at RVA 0x1200.
        pe[opt + 112 + 8..opt + 112 + 12].copy_from_slice(&0x1200u32.to_le_bytes());
        pe[opt + 112 + 12..opt + 112 + 16].copy_from_slice(&40u32.to_le_bytes());
        // Section header table right after optional header (opt + 240).
        let sec = opt + 240;
        pe[sec..sec + 8].copy_from_slice(b".pcdata\0");
        pe[sec + 8..sec + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        pe[sec + 16..sec + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        // Descriptor: ILT=0x1240, Name=0x1280, IAT=0x1260
        pe[0x1200..0x1204].copy_from_slice(&0x1240u32.to_le_bytes());
        pe[0x120c..0x1210].copy_from_slice(&0x1280u32.to_le_bytes());
        pe[0x1210..0x1214].copy_from_slice(&0x1260u32.to_le_bytes());
        let dll = b"api-ms-win-core-libraryloader-l1-2-0.dll\0";
        pe[0x1280..0x1280 + dll.len()].copy_from_slice(dll);
        let sym = b"\0\0GetProcAddress\0";
        pe[0x12c0..0x12c0 + sym.len()].copy_from_slice(sym);
        pe[0x1240..0x1248].copy_from_slice(&0x12c0u64.to_le_bytes());
        let hooked_ptr = 0x0000_7FF8_1234_5678u64;
        pe[0x1260..0x1268].copy_from_slice(&hooked_ptr.to_le_bytes());

        assert_eq!(pe_sections_end(&pe[..0x1000]), Some(0x2000));
        // SAFETY: self-contained buffer with valid length.
        let found = unsafe { find_iat_import(pe.as_ptr() as usize, pe.len(), "GetProcAddress") };
        assert_eq!(found, Some(hooked_ptr as usize));
    }
}
