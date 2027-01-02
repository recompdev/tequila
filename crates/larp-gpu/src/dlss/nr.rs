// Adapted from VODKA v0.7.7 (f87f5a6), GPL-3.0-or-later.
//! NVIDIA DLSS 5 neural rendering ("DLSS-NR") on the title's finished
//! picture. Experimental and off by default. Enable via F10 or the launcher.
//!
//! Adapted from bangforyourbuck-sudo (VODKA #479, 27e8bae), with the
//! capability and debounce design from somacoder (#272, f83fb8d). Based on
//! work by Git-Uzair and morphberry, HDR by Giuseppe Barchetta and
//! resolution scaling by Jx275. GPL-3.0.
//!
//! Feature 18 is reserved in the public NGX headers. The parameter names
//! come from the community integrations and may change with the driver.
//!
//! Native Windows, GeForce RTX only. Every copy of nvngx_dlssnr.dll on
//! NGX's search path must be Authenticode-signed by NVIDIA Corporation.
//! Prefer the signed model when NGX reports support. The separate openNR
//! backend accepts only the pinned build in dlss-nr-compat, outside NGX's
//! folders (larpcity/larp#3157, @Git-Uzair, @morphberry, @clshortfuse).
//!
//! It runs at the title's present ([`present`], from `Host::present`), on
//! the picture the title hands to the display, before frame generation
//! reads it, so generated frames are made from the picture it gives. Its
//! guides are the frame's depth and motion vectors, the copies frame
//! generation gathers at the title's upscaler dispatch
//! ([`crate::dlssfg::peek_for_nr`]); a present without them (a menu, a
//! film) is shown as it is. All on a list of ours on the graphics queue,
//! behind the title's lists and before the present's own: behind every
//! compute flight of the title's in the air too, and marked so that its
//! later compute work goes behind it, since the picture and the guides
//! may be made there (`Host::run_own_over_picture`). It holds the picture
//! until it has run (`nr/shader.hlsl` does the colour work):
//!
//! - a pass of ours makes the "proxy" the model is shown: the picture as
//!   8-bit, display-encoded colour at the model's working size ([`scale`]:
//!   25% to 100% of each side). An HDR10 picture is
//!   brought to linear light relative to the paper white and pressed into
//!   the proxy's range by one hue-keeping scalar;
//! - the model is evaluated on the proxy;
//! - a second pass lays the model's answer on the picture at its own size
//!   and in its own encoding, into a private presentation texture. The
//!   title's image is never a copy destination. Where the source matches
//!   the proxy (full-size SDR), we use the model's answer. Where the source
//!   is finer or brighter than that (the model worked smaller, or an HDR
//!   highlight was pressed into the proxy), the model's change is laid on
//!   as a ratio of each channel's light, so the picture keeps its own
//!   detail and highlights.
//!
//! Not done: the model's interface and mask inputs (planes the title lays
//! over its picture stay out of it; an interface drawn into the picture
//! goes through the model). A floating-point HDR picture (scRGB) is shown
//! as it is; the title presents HDR10.

mod runtime;
mod timing;

use crate::resource::HostTexture;
use std::any::Any;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::core::Interface;

use crate::dlss::{Map, succeeded};
use crate::host::{Host, transition};

/// `NVSDK_NGX_Feature_Reserved18` (`nvsdk_ngx_defs.h`): neural rendering.
const NGX_FEATURE_NEURAL_RENDERING: i32 = 18;

/// The state the proxy is in between lists: read by the model.
const PROXY_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
/// The model output rests in UAV state. The presentation surface rests in COMMON.
const OUTPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;

/// The proxy's and the model's format: the one the model was seen to take.
const PROXY_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

/// HDR10: the most a pixel's light is raised by the model's change (a
/// highlight in a part the model brightened as a whole, at a working size
/// below the picture's).
const MAX_RATIO: f32 = 2.0;

/// Evaluations NGX refuses in a row before neural rendering is given up.
const GIVE_UP_AFTER: u32 = 8;

// Only settings.ini drives these choices. No shader preparation inputs,
// polling or global search path changes. The direct safety override is read once.
// Zero is off, one is waiting for the runtime check. Values above one
// identify a specific activation, so a late probe cannot undo an F10 edit.
const PENDING: u64 = 1;
/// The scale until another is asked. Above it the picture hardly comes closer to that of the full
/// size, while the cost goes on growing with the number of pixels.
const USUAL_SCALE: f32 = 0.7;
static ASKED_SCALE: AtomicU32 = AtomicU32::new(USUAL_SCALE.to_bits());
static EPOCH: AtomicU64 = AtomicU64::new(0);
static NEEDS_CLEANUP: AtomicBool = AtomicBool::new(false);
static GIVEN_UP: OnceLock<String> = OnceLock::new();
static ACTIVE_SCALE: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static NO_INPUTS: AtomicU64 = AtomicU64::new(0);
static NOT_THIS_PICTURE: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static FEATURES: AtomicU64 = AtomicU64::new(0);

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

// #3123 (@0xNic11). The owner is held even while NR is off, including
// after consuming an interrupted session. A second process cannot mistake
// a live marker for a crash or disarm another process's marker.
static RUN: OnceLock<Mutex<Run>> = OnceLock::new();
static DIRECT_LEGACY: AtomicBool = AtomicBool::new(true);
static CLOSED: AtomicBool = AtomicBool::new(false);

struct Run {
    _owner: File,
    marker: PathBuf,
    build: &'static str,
    admitted: bool,
    armed: bool,
}

fn ordinary(metadata: &fs::Metadata) -> io::Result<()> {
    const REPARSE_POINT: u32 = 0x400;
    if metadata.file_attributes() & REPARSE_POINT != 0 {
        return Err(io::Error::other("redirected NR session path"));
    }
    Ok(())
}

impl Run {
    fn acquire(marker: PathBuf, build: &'static str) -> io::Result<Self> {
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        let owner = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(OPEN_REPARSE_POINT)
            .open(marker.with_extension("owner"))?;
        ordinary(&owner.metadata()?)?;
        Ok(Self {
            _owner: owner,
            marker,
            build,
            admitted: false,
            armed: false,
        })
    }

    // Never parse a stale marker. Even a zero-byte write is evidence.
    fn start(&mut self) -> io::Result<bool> {
        match fs::symlink_metadata(&self.marker) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                self.admitted = true;
                Ok(true)
            }
            Err(e) => Err(e),
            Ok(meta) => {
                ordinary(&meta)?;
                fs::remove_file(&self.marker)?;
                Ok(false)
            }
        }
    }

    fn arm(&mut self, evidence: &str) -> io::Result<()> {
        let build = self.build;
        self.persist(|file| writeln!(file, "build={build:.128}\n{evidence:.512}"))
    }

    fn persist(&mut self, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
        if !self.admitted || self.armed {
            return Err(io::Error::other("NR admission closed"));
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&self.marker)?;
        // Keep a torn marker on failure. Never enter the backend before sync.
        write(&mut file)?;
        file.sync_all()?;
        self.armed = true;
        Ok(())
    }

    fn disarm(&mut self) -> io::Result<()> {
        if self.armed {
            ordinary(&fs::symlink_metadata(&self.marker)?)?;
            fs::remove_file(&self.marker)?;
            self.armed = false;
        }
        Ok(())
    }

    fn exit(&mut self, code: u32) -> io::Result<()> {
        if code == 0 {
            self.admitted = false;
            self.disarm()?;
        }
        Ok(())
    }
}

/// Tequila 0.4.3+: openNR keeps running with DLSS FG and the MFG Unlocker by
/// default (it worked on RTX 40 in testing); `LARP_NR_DIRECT_LEGACY=0` enables
/// the VODKA v0.8.0 #3790 guard (`runtime::Evidence::conflict`): RTX 50 always
/// runs, RTX 40 runs with native 2x DLSS FG and pauses openNR only for unlocked
/// 3x/4x, RTX 20/30 pause with any unlocked DLSS FG (#2435/#3756).
fn direct_override(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn guardrails() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::optimization("LARP_NR_GUARDRAILS"))
}

static FORCE_ASKED: AtomicBool = AtomicBool::new(false);

fn force_env_truthy(value: Option<&str>) -> bool {
    value.is_some_and(|v| ["1", "on", "true", "yes"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)))
}

fn forced_by_environment() -> bool {
    static FORCE: OnceLock<bool> = OnceLock::new();
    *FORCE.get_or_init(|| force_env_truthy(std::env::var("LARP_NR_FORCE").ok().as_deref()))
}

/// "force on" (`true`), or one of the other choices. Counts from the next frame.
pub fn ask_force(on: bool) {
    if FORCE_ASKED.swap(on, Relaxed) != on {
        if on && matches!(PAUSE.load(Relaxed), MEMORY | DIRECT) {
            pause(0);
        }
        tracing::info!("DLSS neural rendering: force on = {on}");
    }
}

pub fn force_asked() -> bool {
    FORCE_ASKED.load(Relaxed)
}

/// The choice "force on" or `LARP_NR_FORCE=1`: keep Neural Rendering enabled
/// through VRAM pressure, over-budget pauses, guardrails, session lockouts,
/// direct/unlocked-FG pauses, and relapse backoff. Hardware, driver, DLL and
/// signature/hash safety checks still apply.
pub(crate) fn forced() -> bool {
    force_asked() || forced_by_environment()
}

// The presenter is the first guaranteed runtime-only entry. Keep settings
// queries, shader preparation and offline probes free of file side effects.
fn start_session() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        if !guardrails() || forced() || RUN.get().is_some() {
            return;
        }
        let Some(dir) = session_dir(std::env::var_os("TEQUILA_USER_DIR"), std::env::var_os("LOCALAPPDATA")) else {
            return give_up("Cannot locate local NR session storage".into());
        };
        if let Err(e) = fs::create_dir_all(&dir).and_then(|_| ordinary(&fs::symlink_metadata(&dir)?)) {
            return session_error("Cannot access the NR session folder", e);
        }
        unsafe extern "C" {
            fn atexit(callback: extern "C" fn()) -> i32;
        }
        extern "C" fn close() {
            clean_exit(0);
        }
        // SAFETY: process-lifetime function, registered once before arming.
        if unsafe { atexit(close) } != 0 {
            return give_up("Cannot register NR session cleanup".into());
        }
        begin_run(dir.join("nr-session.lock"), env!("CARGO_PKG_VERSION"));
    });
}

/// The session marker's folder: `cache` in the folder a host launcher named for everything written
/// (`TEQUILA_USER_DIR`, as `larp_core::user_dir` reads it; this crate has no larp-core), else `%LOCALAPPDATA%\LARP`.
fn session_dir(user: Option<OsString>, local: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    absolute(user).map(|dir| dir.join("cache")).or_else(|| absolute(local).map(|dir| dir.join("LARP")))
}

/// Acquire ownership before the first runtime probe.
pub fn begin_run(marker: PathBuf, build: &'static str) {
    DIRECT_LEGACY.store(
        direct_override(std::env::var("LARP_NR_DIRECT_LEGACY").ok().as_deref()),
        Relaxed,
    );
    match Run::acquire(marker, build) {
        Ok(mut run) => {
            match run.start() {
                Ok(true) => {}
                Ok(false) => give_up("Previous NR session was interrupted".into()),
                Err(e) => session_error("Cannot check the NR session marker", e),
            }
            let _ = RUN.set(Mutex::new(run));
        }
        Err(e) => session_error("Cannot own the NR session lock", e),
    }
}

fn session_error(reason: &str, e: io::Error) {
    let detail = e
        .raw_os_error()
        .map_or_else(|| e.to_string(), |code| format!("error {code}"));
    give_up(format!("{reason} ({detail})"));
}

/// No presenter, fence or driver waits on the exit path. Serialize with
/// marker creation so no toggle can rearm it after a clean close.
pub fn clean_exit(code: u32) {
    if code == 0 {
        CLOSED.store(true, Relaxed);
        if let Some(run) = RUN.get()
            && let Err(e) = held(run).exit(code)
        {
            session_error("Cannot clear the NR session marker", e);
        }
    }
}

pub fn ask(on: Option<bool>) {
    if on.unwrap_or(false) {
        let _ = EPOCH.compare_exchange(0, PENDING, Relaxed, Relaxed);
    } else {
        EPOCH.store(0, Relaxed);
        ACTIVE_SCALE.store(0, Relaxed);
    }
}

pub fn asked() -> bool {
    EPOCH.load(Relaxed) != 0
}

/// The dispatch path only needs an atomic read. Never verify a DLL or ask
/// the driver from a dispatch, a settings query or offline preparation.
pub(crate) fn epoch() -> u64 {
    match EPOCH.load(Relaxed) {
        0 | PENDING => 0,
        active => active,
    }
}

/// The model's working scale, each side as a part of the picture's: the
/// nearest step of 5% to what is asked, from 25% to 100%.
pub fn ask_scale(scale: Option<f64>) {
    let bits = scale
        .filter(|v| v.is_finite())
        .map_or(USUAL_SCALE, |v| nearest_scale(v as f32))
        .to_bits();
    ASKED_SCALE.store(bits, Relaxed);
}

fn nearest_scale(v: f32) -> f32 {
    (v.clamp(0.25, 1.0) * 20.0).round() / 20.0
}

pub fn scale() -> f32 {
    f32::from_bits(ASKED_SCALE.load(Relaxed))
}

/// Keep using the current feature while a sequence of scale edits settles.
struct Resolution {
    applied: f32,
    pending: Option<(f32, Instant)>,
}

impl Resolution {
    fn new(applied: f32) -> Self {
        Self {
            applied,
            pending: None,
        }
    }

    fn update(&mut self, requested: f32, now: Instant) -> f32 {
        const DEBOUNCE: Duration = Duration::from_millis(250);
        match self.pending {
            _ if requested == self.applied => self.pending = None,
            Some((value, since)) if value == requested => {
                if now.duration_since(since) >= DEBOUNCE {
                    self.applied = value;
                    self.pending = None;
                }
            }
            _ => self.pending = Some((requested, now)),
        }
        self.applied
    }
}

/// The model's working size for a picture of `size` at `scale`: even, and
/// at least 64 pixels a side (the picture's own size at a scale of 1).
fn work_size(size: [u32; 2], scale: f32) -> [u32; 2] {
    if scale >= 1.0 {
        return size;
    }
    let side = |v: u32| (((v as f32 * scale).round() as u32) & !1).clamp(64.min(v), v);
    [side(size[0]), side(size[1])]
}

/// What the model is told of its work, each 0 to 1 (`larp_game::settings::NrLevel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Intensity,
    Structure,
    Tone,
    Skin,
}

/// The levels asked for ([`Level`], floats), at first [`Tuning::DEFAULT`]'s.
static LEVELS: [AtomicU32; 4] = [
    AtomicU32::new(Tuning::DEFAULT.intensity.to_bits()),
    AtomicU32::new(Tuning::DEFAULT.local_structure.to_bits()),
    AtomicU32::new(Tuning::DEFAULT.local_tone.to_bits()),
    AtomicU32::new(Tuning::DEFAULT.skin_structure.to_bits()),
];
static PRESET: AtomicU32 = AtomicU32::new(Tuning::DEFAULT.preset);
static STYLE: AtomicU32 = AtomicU32::new(Tuning::DEFAULT.style);

/// Which of DLSS 5's neural models (`DLSSNR.Hint.Render.Preset`): 0 to 3. A change recreates the feature.
pub fn ask_preset(preset: Option<u32>) {
    let preset = preset.map_or(Tuning::DEFAULT.preset, |v| v.min(3));
    if PRESET.swap(preset, Relaxed) != preset {
        let _ = EPOCH.fetch_update(Relaxed, Relaxed, |e| (e > PENDING).then_some(e + 1));
    }
}

/// Which look DLSS 5 applies (`DLSSNR.Style`): 0 standard, 1 natural, 2 cinematic, 3.
pub fn ask_style(style: Option<u32>) {
    STYLE.store(style.map_or(Tuning::DEFAULT.style, |v| v.min(3)), Relaxed);
}

/// How the model works from the next frame on, 0 to 1 (skin below 0: as the model likes). Not
/// chosen: as [`Tuning::DEFAULT`] has it. The rows are Beer 0.15.6's (GPL-3.0-or-later).
pub fn ask_level(of: Level, value: Option<f64>) {
    let (least, usual) = match of {
        Level::Intensity => (0.0, Tuning::DEFAULT.intensity),
        Level::Structure => (0.0, Tuning::DEFAULT.local_structure),
        Level::Tone => (0.0, Tuning::DEFAULT.local_tone),
        Level::Skin => (Tuning::DEFAULT.skin_structure, Tuning::DEFAULT.skin_structure),
    };
    let value = value.filter(|v| v.is_finite()).map_or(usual, |v| (v as f32).clamp(least, 1.0));
    LEVELS[of as usize].store(value.to_bits(), Relaxed);
}

/// What the model is told, at its creation and at every evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tuning {
    preset: u32,
    style: u32,
    intensity: f32,
    local_structure: f32,
    local_tone: f32,
    skin_structure: f32,
    auto_mask: bool,
}

impl Tuning {
    const DEFAULT: Tuning = Tuning {
        preset: 0,
        style: 0,
        intensity: 1.0,
        local_structure: 1.0,
        local_tone: 0.0,
        skin_structure: -1.0,
        auto_mask: true,
    };

    /// With the levels asked for now.
    fn asked() -> Tuning {
        let level = |of: Level| f32::from_bits(LEVELS[of as usize].load(Relaxed));
        Tuning {
            preset: PRESET.load(Relaxed),
            style: STYLE.load(Relaxed),
            intensity: level(Level::Intensity),
            local_structure: level(Level::Structure),
            local_tone: level(Level::Tone),
            skin_structure: level(Level::Skin),
            ..Tuning::DEFAULT
        }
    }

    /// Read by the model when the feature is made, and given again at
    /// every evaluation.
    fn set(&self, map: &Map) {
        map.set_f32(c"DLSSNR.Intensity", self.intensity);
        map.set_u32(c"DLSSNR.Style", self.style);
        map.set_f32(c"DLSSNR.LocalStructureStrength", self.local_structure);
        map.set_f32(c"DLSSNR.LocalToneStrength", self.local_tone);
        map.set_f32(c"DLSSNR.SkinStructureStrength", self.skin_structure);
        map.set_u32(c"DLSSNR.UseAutoMask", u32::from(self.auto_mask));
    }
}

fn feature_creation_error(result: u32) -> String {
    format!("NR {result:#x}. Check driver and Get Runtimes")
}

fn failure_status(why: &str) -> String {
    // One 74-column F10 row. Long driver errors remain in the local log.
    let message = format!("{why}. Restart to retry.");
    if message.chars().count() <= 74 {
        message
    } else {
        "Unavailable. See local log for details. Restart to retry.".into()
    }
}

// F10 has one 74-column row. The log gives the full warning (#2435, #3756).
const DIRECT_PAUSE: &str =
    "openNR paused: unlocked FG GPU hang risk. Force: LARP_NR_DIRECT_LEGACY=1";

/// The latest frame determines status. A cumulative count cannot establish
/// that a new resolution or a resumed scene actually evaluated.
pub fn status() -> String {
    if let Some(why) = GIVEN_UP.get() {
        return failure_status(why);
    }
    if !asked() {
        return String::new();
    }
    match PAUSE.load(Relaxed) {
        MEMORY => {
            let frames = WAITING.load(Relaxed);
            return format!("Paused for GPU memory. Waiting for {frames} frames with room to spare.");
        }
        DIRECT => return DIRECT_PAUSE.into(),
        _ => {}
    }
    if !crate::dlss::on() {
        return "Enable DLSS, FSR or XeSS upscaling to use Neural Rendering.".into();
    }
    let applied = f32::from_bits(ACTIVE_SCALE.load(Relaxed));
    if applied == 0.0 {
        return "Waiting for depth and motion vectors from DLSS, FSR or XeSS.".into();
    }
    let mut text = format!(
        "Active at {}{}.",
        scale_name(applied),
        if forced() { " (forced)" } else { "" }
    );
    let requested = scale();
    if requested != applied {
        text.push_str(&format!(" Pending {}.", scale_name(requested)));
    }
    text
}

fn scale_name(scale: f32) -> String {
    format!("{:.0}% resolution", scale.min(1.0) * 100.0)
}

/// Keep the saved preference, but require fresh guides when upscaling resumes.
fn suspend() {
    let _ = EPOCH.fetch_update(Relaxed, Relaxed, |current| {
        (current > PENDING).then_some(PENDING)
    });
    ACTIVE_SCALE.store(0, Relaxed);
}

/// Ends neural rendering for the run, saying why once.
fn give_up(why: String) {
    suspend();
    if GIVEN_UP.set(why.clone()).is_ok() {
        tracing::warn!("DLSS neural rendering: off for the rest of the run: {why}");
    }
}

/// How our passes read and write the title's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picture {
    /// HDR10: PQ over BT.2020.
    hdr: bool,
    /// The format our passes view the picture in.
    view: DXGI_FORMAT,
    /// That view decodes sRGB itself.
    srgb_view: bool,
    /// The resolved picture's format: the view's without sRGB (an
    /// unordered access view cannot be sRGB), and one a copy takes to the
    /// picture.
    store: DXGI_FORMAT,
}

/// The picture's resource format as our passes take it, where they can:
/// 8 or 10 bits a channel, and HDR10 (`hdr`, the swap chain's colour
/// space) only in 10 bits.
fn picture(resource: DXGI_FORMAT, hdr: bool) -> Option<Picture> {
    let (view, srgb_view) = match resource.0 {
        27 | 28 => (28, false),
        29 => (29, true),
        87 | 90 => (87, false),
        91 => (91, true),
        23 | 24 => (24, false),
        _ => return None,
    };
    if hdr && view != 24 {
        return None;
    }
    let store = match view {
        29 => 28,
        91 => 87,
        v => v,
    };
    Some(Picture {
        hdr,
        view: DXGI_FORMAT(view),
        srgb_view,
        store: DXGI_FORMAT(store),
    })
}

fn valid_surface(
    desc: &D3D12_RESOURCE_DESC,
    size: [u32; 2],
    format: DXGI_FORMAT,
    kind: Picture,
) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Width == u64::from(size[0])
        && desc.Height == size[1]
        && size.into_iter().all(|side| side >= 64)
        && desc.MipLevels == 1
        && desc.DepthOrArraySize == 1
        && desc.SampleDesc.Count == 1
        && desc.SampleDesc.Quality == 0
        && desc.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 == 0
        && format == kind.store
}

fn usable(device: &ID3D12Device, format: DXGI_FORMAT, store: bool, sample: bool) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: format,
        ..Default::default()
    };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            (&raw mut support).cast(),
            size_of_val(&support) as u32,
        )
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_LOAD.0 != 0
        && (!sample || support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0)
        && (!store
            || (support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
                && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0))
}

/// Whether the device takes our passes' views of `picture`.
fn takes(device: &ID3D12Device, picture: Picture) -> bool {
    usable(device, picture.view, false, false)
        && usable(device, picture.store, true, false)
        && usable(device, PROXY_FORMAT, true, true)
}

/// Lower bound for the two proxy-sized textures and full-size resolve.
/// NGX can still refuse creation if its own allocations do not fit.
fn texture_bytes(size: [u32; 2], work: [u32; 2]) -> u64 {
    let pixels = |[w, h]: [u32; 2]| u64::from(w) * u64::from(h);
    pixels(size)
        .saturating_mul(4)
        .saturating_add(pixels(work).saturating_mul(8))
}

fn fits_budget(memory: Option<crate::cardmem::Figures>, size: [u32; 2], work: [u32; 2]) -> bool {
    let Some(crate::cardmem::Figures { budget, used, .. }) = memory else {
        return false;
    };
    budget > used && budget - used >= texture_bytes(size, work)
}

/// `memory` with the textures of `made`, still resident and about to be
/// replaced, not counted: a resize is not charged for both sets at once.
fn replacing(memory: Option<crate::cardmem::Figures>, made: Option<Made>) -> Option<crate::cardmem::Figures> {
    let freed = made.map_or(0, |m| texture_bytes(m.size, m.work));
    memory.map(|f| crate::cardmem::Figures { used: f.used.saturating_sub(freed), ..f })
}

/// [`fits_budget`] with [`RESUME_MARGIN`] to spare past the textures' own
/// need: what a pause for memory waits for before NR comes back, so the
/// textures it makes again do not put the card straight back at its budget.
fn fits_to_resume(memory: Option<crate::cardmem::Figures>, size: [u32; 2], work: [u32; 2]) -> bool {
    fits_budget(
        memory.map(|f| crate::cardmem::Figures { used: f.used.saturating_add(RESUME_MARGIN), ..f }),
        size,
        work,
    )
}

fn fresh_dispatch(serial: u64, last: u64) -> bool {
    serial != 0 && serial != last
}

fn slot_available(next: u64, finished: u64) -> bool {
    next.saturating_sub(u64::from(VIEW_RING)) <= finished
}

/// A motion vector scale as the upscalers take it: 0 says none, which is 1.
fn scale_or_one(v: f32) -> f32 {
    if v == 0.0 { 1.0 } else { v }
}

/// The part of a guide texture the frame uses, within the texture: the
/// whole texture where the frame did not say (a size of 0).
fn guide_region(used: [u32; 2], texture: [u32; 2]) -> [u32; 2] {
    [
        if used[0] == 0 {
            texture[0]
        } else {
            used[0].min(texture[0])
        },
        if used[1] == 0 {
            texture[1]
        } else {
            used[1].min(texture[1])
        },
    ]
}

/// The NGX feature and the map it is made and evaluated with.
struct Feature {
    inner: Arc<runtime::Feature>,
    /// Our fence's value behind the list that made it: evaluated only on
    /// lists that run after that one has finished.
    made_at: u64,
    /// Nothing was evaluated with it yet: the model's history starts anew.
    fresh: bool,
}

/// Our three textures: the proxy the model is shown and what it gives,
/// at its working size, and the resolved picture at the picture's.
struct Textures {
    proxy: ID3D12Resource,
    model: ID3D12Resource,
    resolved: Arc<HostTexture>,
}

/// What the textures and the feature are made for: made again when any of
/// it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Made {
    size: [u32; 2],
    work: [u32; 2],
    picture: Picture,
}

/// Our compute passes (`nr/shader.hlsl`): the root signature, the
/// pipeline and a ring of descriptors.
#[derive(Clone)]
struct Pass {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
}

const SHADER: &str = include_str!("nr/shader.hlsl");

/// `LARP_NR_ENCODE_ONE_TAP=0`: the encode pass takes its four taps at the
/// picture's own size too, where they are all the same pixel.
fn encode_one_tap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::optimization("LARP_NR_ENCODE_ONE_TAP"))
}

/// The shader's constants, as its `Params`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Constants {
    mode: u32,
    hdr: u32,
    src_srgb: u32,
    same_size: u32,
    src: [u32; 2],
    work: [u32; 2],
    white: f32,
    max_ratio: f32,
    pad: [f32; 2],
}

const CONSTANT_WORDS: u32 = (size_of::<Constants>() / 4) as u32;
const _: () = assert!(CONSTANT_WORDS == 12);

/// Descriptors a frame takes: three views read and one written, for each
/// of the two passes.
const VIEWS_PER_FRAME: u32 = 8;
/// Frames whose descriptors are kept before they are written again: more
/// than lists of ours are ever in flight.
const VIEW_RING: u32 = 16;

impl Pass {
    fn new(device: &ID3D12Device) -> Result<Pass, String> {
        let ranges = [
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 3,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 0,
            },
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
                NumDescriptors: 1,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 3,
            },
        ];
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: CONSTANT_WORDS,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let code = crate::host::compile(
            SHADER,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
        )
        .map_err(|e| format!("its shader did not compile ({e})"))?;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: the descriptions point at live parameters, ranges, sampler
        // and code; the blob's bytes are used before it is dropped.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(|e| format!("its root signature was refused ({e})"))?;
            let blob = blob.ok_or("no root signature blob")?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device
                .CreateRootSignature(0, bytes)
                .map_err(|e| format!("its root signature was not made ({e})"))?;
            let pipeline: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .map_err(|e| format!("its pipeline was not made ({e})"))?;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEWS_PER_FRAME * VIEW_RING,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| format!("its descriptor heap was not made ({e})"))?;
            crate::hostmem::descriptor_heap(device, &views);
            Ok(Pass {
                device: device.clone(),
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                root,
                pipeline,
                views,
            })
        }
    }

    /// Records one dispatch over `groups_of` pixels into `list`: `read` as
    /// t0 to t2 (none: a null view), `target` as u0, with `constants`.
    /// Descriptors from `slot` on are written: no list still to run may
    /// use them.
    ///
    /// # Safety
    /// An open list of ours; the resources live and in the states the
    /// views ask for until the list has run.
    unsafe fn dispatch(
        &self,
        list: &ID3D12GraphicsCommandList,
        slot: u32,
        read: [Option<(&ID3D12Resource, DXGI_FORMAT)>; 3],
        target: (&ID3D12Resource, DXGI_FORMAT),
        constants: &Constants,
        groups_of: [u32; 2],
    ) {
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + ((slot + at) * self.step) as usize,
        };
        let srv = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        // SAFETY: the caller's.
        unsafe {
            for (at, view) in read.iter().enumerate() {
                let at = cpu(at as u32);
                match view {
                    Some((resource, format)) => {
                        self.device
                            .CreateShaderResourceView(*resource, Some(&srv(*format)), at)
                    }
                    None => self.device.CreateShaderResourceView(
                        None::<&ID3D12Resource>,
                        Some(&srv(PROXY_FORMAT)),
                        at,
                    ),
                }
                crate::shows::wrote(
                    at,
                    view.map(|(r, _)| r),
                    "as a view of neural rendering's passes",
                );
            }
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: target.1,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: 0,
                        PlaneSlice: 0,
                    },
                },
            };
            self.device.CreateUnorderedAccessView(
                target.0,
                None::<&ID3D12Resource>,
                Some(&uav),
                cpu(3),
            );
            crate::shows::wrote(
                cpu(3),
                Some(target.0),
                "as the target of neural rendering's passes",
            );
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, CONSTANT_WORDS, (&raw const *constants).cast(), 0);
            list.SetComputeRootDescriptorTable(
                1,
                D3D12_GPU_DESCRIPTOR_HANDLE {
                    ptr: self.gpu + u64::from(slot * self.step),
                },
            );
            list.Dispatch(groups_of[0].div_ceil(8), groups_of[1].div_ceil(8), 1);
        }
    }
}

/// A title texture a list of ours reads, held until that list
/// has run (the title may let go of it before then), and let go of then
/// the way the host lets go of what its lists name ([`crate::host::retire`]).
struct Held(Option<ID3D12Resource>);

impl Drop for Held {
    fn drop(&mut self) {
        if let Some(texture) = self.0.take() {
            crate::host::retire(texture);
        }
    }
}

/// A list of ours and its allocator, and our fence's value behind its last run.
struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

/// Everything neural rendering has on the host, under one lock.
struct State {
    fence: ID3D12Fence,
    /// The value last signalled behind a list of ours.
    sent: u64,
    lists: Vec<OwnList>,
    /// What the textures and the feature are made for.
    made_for: Option<Made>,
    /// Our passes, made at the first frame.
    pass: Option<Pass>,
    textures: Option<Textures>,
    session: Option<Arc<runtime::Backend>>,
    feature: Option<Feature>,
    /// Things lists of ours name, each until our fence passes its value.
    retiring: Vec<(u64, Box<dyn Any + Send>)>,
    /// The dispatch whose inputs were last evaluated with.
    last_serial: u64,
    epoch: u64,
    resolution: Resolution,
    timer: Option<timing::Timer>,
    /// The last present was not evaluated: the model's history is not of
    /// the frame before this one.
    gap: bool,
    failures: u32,
    /// The session marker is on disk for us ([`State::mark`]).
    marked: bool,
}

// SAFETY: host objects that are free-threaded, used by whoever holds the lock.
unsafe impl Send for State {}

const MEMORY: u32 = 1;
const DIRECT: u32 = 2;
static PAUSE: AtomicU32 = AtomicU32::new(0);
/// The frames the pause for memory waits for, for F10 ([`Recovery::shown`]).
static WAITING: AtomicU32 = AtomicU32::new(QUICK_FRAMES as u32);

fn pause(reason: u32) {
    // Written under `STATE`'s lock alone. F10 only reads the snapshot.
    if PAUSE.load(Relaxed) != reason {
        PAUSE.store(reason, Relaxed);
        match reason {
            MEMORY => tracing::warn!("DLSS neural rendering: paused for GPU memory pressure"),
            DIRECT => tracing::warn!(
                "DLSS neural rendering: openNR paused to avoid a known GPU hang with unlocked DLSS FG \
                 (MFG Unlocker or the INT8 DLSS-G hook; RTX 40 3x/4x, RTX 20/30 any) (#2435/#3756). \
                 Native 2x on RTX 40 and all of RTX 50 keep running. Set LARP_NR_DIRECT_LEGACY=1 at your own risk."
            ),
            _ => tracing::info!("DLSS neural rendering: resuming with fresh guides"),
        }
    }
}

// Lives across teardown and F10 changes. Only the presenter advances it.
#[derive(Default)]
struct Recovery {
    /// Distinct frames in a row with room to resume ([`fits_to_resume`]).
    good: u16,
    /// The last of those in a row with the card under its target as well
    /// ([`under_target`]).
    clean: u16,
    last: Option<u64>,
    /// Paused far past the budget, or again soon after a resume: only
    /// [`Self::slow_wait`] good frames resume.
    slow: bool,
    /// Consecutive relapses within [`THRASH_FRAMES`]: doubles the slow wait
    /// (up to 32x, adapted from VODKA v0.9.2 `2fd4ae3d47`).
    relapses: u8,
}

impl Recovery {
    fn slow_wait(&self) -> u16 {
        let shift = self.relapses.saturating_sub(1).min(5);
        SLOW_FRAMES.saturating_mul(1u16 << shift)
    }

    /// The frames F10 says this pause waits for.
    fn shown(&self) -> u16 {
        if self.slow { self.slow_wait() } else { QUICK_FRAMES }
    }

    /// Whether NR may resume after `frame`. `clean` counts only with `good`.
    fn observe(&mut self, frame: u64, good: bool, clean: bool) -> bool {
        if !good {
            self.good = 0;
            self.clean = 0;
        } else if self.last != Some(frame) {
            self.good = self.good.saturating_add(1);
            self.clean = if clean { self.clean.saturating_add(1) } else { 0 };
        }
        self.last = Some(frame);
        if self.slow {
            self.good >= self.slow_wait()
        } else {
            self.clean >= QUICK_FRAMES || self.good >= RESUME_FRAMES
        }
    }
}

/// Room past the NR textures' own need ([`fits_budget`]) a pause for memory
/// waits for before resuming ([`fits_to_resume`]); also the card's headroom
/// under which streaming pressure counts against NR ([`roomy`]).
const RESUME_MARGIN: u64 = 256 << 20;
/// Distinct frames in a row with that room and the card under its target
/// ([`under_target`]) a pause for memory waits for, unless it was severe or
/// a repeat ([`SLOW_FRAMES`]): Leo's phone left 800 MB free and still held
/// DLSS 5 out for 300 frames.
const QUICK_FRAMES: u16 = 75;
/// Distinct frames in a row with that room, the card above its target, such
/// a pause waits for.
const RESUME_FRAMES: u16 = 120;
/// What a pause far past the budget ([`SEVERE_OVER`]), or one within
/// [`THRASH_FRAMES`] of a resume, waits for.
const SLOW_FRAMES: u16 = 300;
/// A pause this many frames or fewer after a resume is a repeat: the card
/// cannot hold NR yet, and resuming again soon would only thrash.
const THRASH_FRAMES: u64 = 1800;
/// How far past its budget the card must be for a frame to count against a
/// running NR ([`CARD_FRAMES`]); a crossing within it is the budget's own
/// wobble at a full card (RTX 50 / 12 GB at 4K).
const OVER_SLACK: u64 = 64 << 20;
/// Frames in a row over the budget by more than [`OVER_SLACK`] (and at most
/// [`SEVERE_OVER`]) before a running NR lets its feature and textures go:
/// opening the in-game phone or a menu makes its pictures and targets for a
/// few frames, a crossing that passes before this.
const CARD_FRAMES: u16 = 12;
/// Frames in a row of streaming pressure (level 3 and up) on a card short of
/// [`RESUME_MARGIN`] before a running NR lets go. The level is the streamed
/// textures' pool's (a menu or the in-game phone loading its pictures raises
/// it, and it falls only after 150 calm frames): with the card's own room to
/// spare it never counts, whatever it says.
const LEVEL_FRAMES: u16 = 12;
/// Over the budget by this much: a running NR lets go at once.
const SEVERE_OVER: u64 = 256 << 20;

/// The card at or under its target (`crate::cardmem::Figures::target`).
fn under_target(memory: Option<crate::cardmem::Figures>) -> bool {
    memory.is_some_and(|f| f.budget != 0 && f.used <= f.target())
}

/// The card has [`RESUME_MARGIN`] of its budget free. No figures: no room known.
fn roomy(memory: Option<crate::cardmem::Figures>) -> bool {
    memory.is_some_and(|f| f.budget != 0 && f.budget.saturating_sub(f.used) >= RESUME_MARGIN)
}

/// Streaming pressure that counts against NR: level 3 and up with the card
/// short of room ([`roomy`]).
fn streaming_tight(level: u32, memory: Option<crate::cardmem::Figures>) -> bool {
    level >= 3 && !roomy(memory)
}

/// Pressure that keeps NR from starting or resuming: the card over its
/// budget, or [`streaming_tight`].
fn pressured(level: u32, memory: Option<crate::cardmem::Figures>) -> bool {
    streaming_tight(level, memory) || memory.is_some_and(|f| f.over_budget())
}

/// The card over its budget by more than `by`.
fn over_by(memory: Option<crate::cardmem::Figures>, by: u64) -> bool {
    memory.is_some_and(|f| f.budget != 0 && f.used > f.budget.saturating_add(by))
}

/// Pressured frames in a row, each frame counted once.
#[derive(Clone, Copy, Default)]
struct Strain {
    frames: u16,
    last: Option<u64>,
}

impl Strain {
    const NEW: Self = Self { frames: 0, last: None };

    fn observe(&mut self, frame: u64, bad: bool) -> u16 {
        if !bad {
            self.frames = 0;
        } else if self.last != Some(frame) {
            self.frames = self.frames.saturating_add(1);
        }
        self.last = Some(frame);
        self.frames
    }
}

struct Presenter {
    state: Option<State>,
    recovery: Option<Recovery>,
    /// The frame the last pause for memory resumed at ([`THRASH_FRAMES`]).
    resumed: Option<u64>,
    /// Consecutive relapses within [`THRASH_FRAMES`] (reset after a calm span).
    relapses: u8,
    /// Frames in a row over the budget past [`OVER_SLACK`] ([`CARD_FRAMES`]).
    card_strain: Strain,
    /// Frames in a row of [`streaming_tight`] ([`LEVEL_FRAMES`]).
    level_strain: Strain,
}

static STATE: Mutex<Presenter> = Mutex::new(Presenter {
    state: None,
    recovery: None,
    resumed: None,
    relapses: 0,
    card_strain: Strain::NEW,
    level_strain: Strain::NEW,
});

impl Presenter {
    /// Whether NR stays paused for memory this frame, or skips the check and
    /// clears any relapse/strain backoff when `forced` is true.
    fn should_block_memory(
        &mut self,
        forced: bool,
        guardrails: bool,
        running: bool,
        frame: u64,
        level: u32,
        memory: Option<crate::cardmem::Figures>,
        size: [u32; 2],
        work: [u32; 2],
    ) -> bool {
        if forced {
            self.recovery = None;
            self.relapses = 0;
            self.card_strain = Strain::NEW;
            self.level_strain = Strain::NEW;
            return false;
        }
        guardrails && self.memory_blocked(running, frame, level, memory, size, work)
    }

    /// Whether NR stays paused for memory this frame. `running`: NR's
    /// feature and textures are made (they are kept through a short crossing
    /// of the budget, and a pause resumes only once they are let go).
    fn memory_blocked(
        &mut self,
        running: bool,
        frame: u64,
        level: u32,
        memory: Option<crate::cardmem::Figures>,
        size: [u32; 2],
        work: [u32; 2],
    ) -> bool {
        let card_frames = self.card_strain.observe(frame, over_by(memory, OVER_SLACK));
        let level_frames = self.level_strain.observe(frame, streaming_tight(level, memory));
        let bad = pressured(level, memory);
        if self.recovery.is_none() {
            // A running NR is never charged for its own resident textures,
            // and keeps them through a short crossing (a menu, the phone);
            // pressure that lasts, or goes far past the budget, pauses it.
            // One not yet running starts only without pressure.
            let pause = if running {
                over_by(memory, SEVERE_OVER) || card_frames >= CARD_FRAMES || level_frames >= LEVEL_FRAMES
            } else {
                bad
            };
            if !pause {
                return false;
            }
        }
        let good = !bad && !running && fits_to_resume(memory, size, work);
        if self.recovery(frame, over_by(memory, SEVERE_OVER)).observe(frame, good, under_target(memory)) {
            self.recovery = None;
            self.resumed = Some(frame);
            return false;
        }
        true
    }

    /// The pause for memory, begun at `frame` if there is none: slow
    /// ([`SLOW_FRAMES`]) when `severe` or within [`THRASH_FRAMES`] of the
    /// last resume, doubling on consecutive relapses (up to 32x).
    fn recovery(&mut self, frame: u64, severe: bool) -> &mut Recovery {
        let repeat = self.resumed.is_some_and(|at| frame.saturating_sub(at) <= THRASH_FRAMES);
        let relapses = &mut self.relapses;
        self.recovery.get_or_insert_with(|| {
            *relapses = if repeat { relapses.saturating_add(1).min(6) } else { 0 };
            let recovery = Recovery { slow: severe || repeat, relapses: *relapses, ..Recovery::default() };
            WAITING.store(u32::from(recovery.shown()), Relaxed);
            recovery
        })
    }

    fn stop(&mut self) {
        suspend();
        if NEEDS_CLEANUP.load(Relaxed) {
            release(&mut self.state);
            if self.state.is_none() {
                crate::dlssfg::release_nr_inputs();
                NEEDS_CLEANUP.store(false, Relaxed);
            }
        }
    }
}

fn reap_completed<T>(finished: u64, retiring: &mut Vec<(u64, T)>) -> Option<u64> {
    // D3D12 reports device removal as UINT64_MAX. No work can be inferred
    // complete, including timestamp readbacks and command allocator reuse.
    if finished == u64::MAX {
        return None;
    }
    retiring.retain(|(value, _)| *value > finished);
    Some(finished)
}

// VODKA #2752 (658fe2e), GPL-3.0-or-later. Diagnostics must never
// wait on a thread doing session I/O. Return an owned value so we also
// release the lock before entering logging or the host failure handler.
fn try_snapshot<T, U>(lock: &Mutex<T>, copy: impl FnOnce(&T) -> U) -> Option<U> {
    let guard = lock.try_lock().ok()?;
    Some(copy(&guard))
}

impl State {
    fn submission_failure(&self, reason: std::fmt::Arguments<'_>) -> ! {
        let armed = RUN.get().and_then(|run| try_snapshot(run, |r| r.armed));
        tracing::error!(
            sent = self.sent,
            serial = self.last_serial,
            epoch = self.epoch,
            retiring = self.retiring.len(),
            lists = self.lists.len(),
            ?armed,
            "DLSS neural rendering: {reason}"
        );
        // Preserve the host's device reason, crash handler and dump policy.
        crate::host::fail(format_args!("DLSS neural rendering: {reason}"))
    }

    fn new(host: &Host) -> Option<State> {
        // SAFETY: plain object creation.
        let fence = unsafe {
            host.device
                .CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE)
        }
        .ok()?;
        Some(State {
            fence,
            sent: 0,
            lists: Vec::new(),
            made_for: None,
            pass: None,
            textures: None,
            session: None,
            feature: None,
            retiring: Vec::new(),
            last_serial: 0,
            epoch: epoch(),
            resolution: Resolution::new(scale()),
            timer: timing::Timer::new(host),
            gap: true,
            failures: 0,
            marked: false,
        })
    }

    /// Writes the session marker, if it is not on disk for us yet: before
    /// the backend's first call, and before the first evaluation after
    /// [`make_ahead`] took it away. False if it cannot be, and then neural
    /// rendering is given up.
    fn mark(&mut self, evidence: &runtime::Evidence) -> bool {
        if self.marked || !guardrails() || forced() {
            return true;
        }
        let Some(run) = RUN.get() else {
            give_up("Cannot own the NR session lock".into());
            return false;
        };
        if let Err(e) = held(run).arm(&evidence.describe()) {
            session_error("Cannot persist the NR session marker", e);
            return false;
        }
        self.marked = true;
        true
    }

    /// Takes the marker away again: the backend has nothing to do until the
    /// next [`State::mark`].
    fn unmark(&mut self) {
        if std::mem::take(&mut self.marked)
            && let Some(run) = RUN.get()
            && let Err(e) = held(run).disarm()
        {
            session_error("Cannot clear the NR session marker", e);
        }
    }

    /// Lets go of what lists that have finished named; our fence's value.
    fn reap(&mut self) -> u64 {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        let Some(finished) = reap_completed(finished, &mut self.retiring) else {
            self.submission_failure(format_args!(
                "device removed while checking the submission fence"
            ));
        };
        if let Some(timer) = &mut self.timer {
            timer.reap(finished);
        }
        finished
    }

    /// Keeps `thing` until the list of ours run last has finished.
    fn retire(&mut self, thing: Box<dyn Any + Send>) {
        self.retiring.push((self.sent, thing));
    }

    /// The feature and the textures, kept until no list names them.
    fn retire_made(&mut self) {
        if let Some(feature) = self.feature.take() {
            self.retire(Box::new(feature));
        }
        if let Some(textures) = self.textures.take() {
            self.retire(Box::new(textures));
        }
        self.made_for = None;
        self.gap = true;
    }

    /// Records with `record` into a list of ours whose last run has
    /// finished (a new one if none has), runs it on the graphics queue
    /// behind everything sent to it so far and every compute flight in the
    /// air, as a send the compute queue's later work goes behind
    /// (`Host::run_own_over_picture`), and signals our fence behind it.
    /// False if there was no list or it did not run.
    fn run(&mut self, host: &Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        let finished = self.reap();
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator = host
                            .device
                            .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(
                            0,
                            D3D12_COMMAND_LIST_TYPE_DIRECT,
                            &allocator,
                            None,
                        )?;
                        crate::host::name(&list, || "dlss nr".to_owned());
                        list.Close()?;
                        Ok(OwnList {
                            allocator,
                            list,
                            sent: 0,
                        })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.lists.push(list);
                        self.lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "DLSS neural rendering: no host list");
                        return false;
                    }
                }
            }
        };
        let own = &mut self.lists[index];
        // SAFETY: the list's last run has finished and `record` records into an open list.
        let recorded = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()
            })()
        };
        if let Err(error) = recorded {
            tracing::warn!(%error, "DLSS neural rendering: a list of ours did not record");
            return false;
        }
        // The queue may have accepted the list before signalling failed:
        // what it names cannot be let go without the fence.
        if let Err(error) = host.run_own_over_picture(&own.list, &self.fence, self.sent + 1) {
            self.submission_failure(format_args!(
                "a submitted list could not be tracked ({error})"
            ));
        }
        self.sent += 1;
        own.sent = self.sent;
        true
    }
}

/// A texture of ours for a picture of `width` by `height` in `format`.
fn texture(
    host: &Host,
    [width, height]: [u32; 2],
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(width),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: flags,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    unsafe {
        host.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            None,
            &mut made,
        )
    }
    .map_err(|e| {
        format!(
            "a {width}x{height} texture of format {} could not be made ({e})",
            format.0
        )
    })?;
    made.inspect(|t| crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t))
        .ok_or_else(|| "a texture was not made".to_owned())
}

/// A map of the core's for the feature, with what the model reads when the
/// feature is made: its size, its tuning, and no interface or mask inputs.
fn configure_creation(map: &Map, [width, height]: [u32; 2], tuning: &Tuning) {
    map.set_u32(c"DLSSNR.Enabled", 1);
    map.set_u32(c"DLSSNR.Width", width);
    map.set_u32(c"DLSSNR.Height", height);
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"DLSSNR.Hint.Render.Preset", tuning.preset);
    tuning.set(map);
    map.set_u32(c"DLSSNR.UICorrection", 1);
    for name in [
        c"DLSSNR.ControlMask",
        c"DLSSNR.UI",
        c"DLSSNR.UIAlpha",
        c"DLSSNR.Backbuffer",
    ] {
        map.set_resource(name, std::ptr::null_mut());
    }
    for name in [
        c"DLSSNR.UISubrectBaseX",
        c"DLSSNR.UISubrectBaseY",
        c"DLSSNR.UISubrectWidth",
        c"DLSSNR.UISubrectHeight",
        c"DLSSNR.UIAlphaSubrectBaseX",
        c"DLSSNR.UIAlphaSubrectBaseY",
        c"DLSSNR.UIAlphaSubrectWidth",
        c"DLSSNR.UIAlphaSubrectHeight",
        c"DLSSNR.BackbufferSubrectBaseX",
        c"DLSSNR.BackbufferSubrectBaseY",
        c"DLSSNR.BackbufferSubrectWidth",
        c"DLSSNR.BackbufferSubrectHeight",
    ] {
        map.set_u32(name, 0);
    }
}

/// What one evaluation is given.
struct Frame<'a> {
    textures: &'a Textures,
    inputs: &'a crate::dlssfg::NrInputs,
    size: [u32; 2],
    reset: bool,
}

/// What the model reads at an evaluation: the frame's resources, the part
/// of each it uses, and how its guides are encoded.
fn set_evaluation(map: &Map, frame: &Frame, tuning: &Tuning) {
    let Frame {
        textures,
        inputs,
        size,
        reset,
    } = frame;
    map.set_resource(c"DLSSNR.Color", textures.proxy.as_raw());
    map.set_resource(c"DLSSNR.Depth", inputs.depth.as_raw());
    map.set_resource(c"DLSSNR.MVec", inputs.vectors.as_raw());
    map.set_resource(c"DLSSNR.Output", textures.model.as_raw());
    map.set_u32(c"DLSSNR.Enabled", 1);
    map.set_u32(c"DLSSNR.Width", size[0]);
    map.set_u32(c"DLSSNR.Height", size[1]);
    map.set_u32(c"DLSSNR.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSNR.Reset", u32::from(*reset));
    let extent = |texture: &ID3D12Resource| {
        // SAFETY: a live resource.
        let desc = unsafe { texture.GetDesc() };
        [desc.Width as u32, desc.Height]
    };
    let depth = guide_region(inputs.render, extent(&inputs.depth));
    let vectors = guide_region(inputs.vectors_size, extent(&inputs.vectors));
    for (base_x, base_y, width, height, region) in [
        (
            c"DLSSNR.ColorSubrectBaseX",
            c"DLSSNR.ColorSubrectBaseY",
            c"DLSSNR.ColorSubrectWidth",
            c"DLSSNR.ColorSubrectHeight",
            *size,
        ),
        (
            c"DLSSNR.OutputSubrectBaseX",
            c"DLSSNR.OutputSubrectBaseY",
            c"DLSSNR.OutputSubrectWidth",
            c"DLSSNR.OutputSubrectHeight",
            *size,
        ),
        (
            c"DLSSNR.DepthSubrectBaseX",
            c"DLSSNR.DepthSubrectBaseY",
            c"DLSSNR.DepthSubrectWidth",
            c"DLSSNR.DepthSubrectHeight",
            depth,
        ),
        (
            c"DLSSNR.MVecSubrectBaseX",
            c"DLSSNR.MVecSubrectBaseY",
            c"DLSSNR.MVecSubrectWidth",
            c"DLSSNR.MVecSubrectHeight",
            vectors,
        ),
    ] {
        map.set_u32(base_x, 0);
        map.set_u32(base_y, 0);
        map.set_u32(width, region[0]);
        map.set_u32(height, region[1]);
    }
    // The title's own encoding, as its upscaler is told it.
    map.set_f32(c"DLSSNR.MVecScaleX", scale_or_one(inputs.vectors_scale[0]));
    map.set_f32(c"DLSSNR.MVecScaleY", scale_or_one(inputs.vectors_scale[1]));
    tuning.set(map);
}

/// Lets go of everything once no list of ours is still to run; until then
/// it is kept, and asked again at the next present.
fn release(state: &mut Option<State>) {
    let Some(s) = state.as_mut() else { return };
    s.retire_made();
    if s.reap() >= s.sent {
        *state = None;
        if let Some(run) = RUN.get()
            && let Err(e) = held(run).disarm()
        {
            session_error("Cannot clear the NR session marker", e);
        }
        tracing::info!("DLSS neural rendering: off; its feature and textures are released");
    }
}

/// Bytes a pixel of the render size that the title's targets take: 2400 MB
/// at 2560x1440.
const TARGET_BYTES: u64 = 680;
/// The longest [`make_room`] waits for the old targets to go, and for the
/// lists of the last presents.
const ROOM_WAIT: Duration = Duration::from_millis(250);
/// How long the system's figure may come after the last drop.
const ROOM_SETTLE: Duration = Duration::from_millis(20);

/// The card holds the title's targets for a picture of `size`, rendered at
/// `scale` of it, beside all it holds now, within its budget. No figures: no
/// shortage known.
fn targets_fit(memory: Option<crate::cardmem::Figures>, size: [u32; 2], scale: f32) -> bool {
    let pixels = (size[0] as f32 * scale) as u64 * (size[1] as f32 * scale) as u64;
    let need = pixels * TARGET_BYTES;
    memory.is_none_or(|f| f.budget == 0 || f.used.saturating_add(need) <= f.budget)
}

/// Whether the card has room (`fits`) within `most`. What was let go of is
/// dropped on the reaper: until it is through (`dropped`), and
/// [`ROOM_SETTLE`] longer, no room yet does not mean none.
fn room_within(most: Duration, mut fits: impl FnMut() -> bool, dropped: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    let mut through: Option<Instant> = None;
    while !fits() {
        if start.elapsed() >= most || through.is_some_and(|at| at.elapsed() >= ROOM_SETTLE) {
            return false;
        }
        if dropped() {
            through.get_or_insert_with(Instant::now);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    true
}

/// The title's frame reset is about to make its targets at another size,
/// `scale` of the picture's (`crate::dlss::resetting`), and has let go of
/// the old ones (`crate::slotfree::frame_reset`). Where the card cannot hold
/// the new ones all the same, NR pauses here, as it would for memory at the
/// next present: that one comes only once they are all made. (In the one
/// change measured with NR on, the card was 905 MB over its budget meanwhile,
/// and a target took up to 114 ms to make.) What the last presents sent is
/// waited for, no longer than [`ROOM_WAIT`]; if it still runs then, the next
/// present lets go.
/// `LARP_NR_ROOM_FIRST=0` leaves it to the next present.
pub(crate) fn make_room(scale: f32) {
    if !NEEDS_CLEANUP.load(Relaxed) || !guardrails() || forced() || !crate::optimization("LARP_NR_ROOM_FIRST") {
        return;
    }
    let Some(made) = held(&STATE).state.as_ref().and_then(|s| s.made_for) else { return };
    // Asked anew: the frame's own figures are from before the old ones went.
    let fits = || targets_fit(crate::cardmem::fresh_figures(), made.size, scale);
    if room_within(ROOM_WAIT, fits, crate::renderopt::reaped) {
        return;
    }
    let mut presenter = held(&STATE);
    if asked() {
        let frame = crate::frame::current();
        presenter.recovery(frame, false).observe(frame, false, false);
        pause(MEMORY);
    }
    let start = Instant::now();
    presenter.stop();
    while presenter.state.is_some() && start.elapsed() < ROOM_WAIT {
        std::thread::sleep(Duration::from_millis(1));
        presenter.stop();
    }
}

/// Presents of one picture in a row, with nothing to evaluate, before all
/// this needs is made for it ([`ask_ahead`]).
const AHEAD_AFTER: u32 = 60;
/// What must be free below the card's target for that: the model's own
/// memory (1.2 GB at 3840x2160) and room for what is still loading.
const AHEAD_ROOM: u64 = 2 << 30;

/// When to make things ahead, and whether a thread is at it.
struct Ahead {
    seen: Option<Made>,
    presents: u32,
    /// The activation ([`epoch`]) it was last decided for: once for each.
    decided: u64,
    /// A thread makes them now: the presenter must not make them as well.
    busy: bool,
}

impl Ahead {
    const NEW: Self = Self { seen: None, presents: 0, decided: 0, busy: false };

    /// A present with nothing to evaluate, of a picture that needs `made`
    /// (`None`: of one that is not taken). What to make now, if anything.
    fn due(&mut self, made: Option<Made>, epoch: u64) -> Option<Made> {
        if self.busy || self.decided == epoch {
            return None;
        }
        if self.seen != made {
            self.seen = made;
            self.presents = 0;
        }
        self.presents = self.presents.saturating_add(1);
        let made = made.filter(|_| self.presents >= AHEAD_AFTER)?;
        self.decided = epoch;
        Some(made)
    }
}

static AHEAD: Mutex<Ahead> = Mutex::new(Ahead::NEW);

/// The card has [`AHEAD_ROOM`] below its target. No figures: no room known.
fn room_ahead(memory: Option<crate::cardmem::Figures>) -> bool {
    memory.is_some_and(|f| f.budget != 0 && f.used.saturating_add(AHEAD_ROOM) <= f.target())
}

/// A present with no guides and nothing made yet: a menu or a loading
/// screen. The first frame of the world would wait inside its present for
/// everything made here (347 to 478 ms at 3840x2160 in the runs measured),
/// and the title behind it. So once the title has an upscaler context and
/// has shown the same picture for a while, a thread of its own makes it.
/// `LARP_NR_AHEAD=0` leaves it to that first frame.
fn ask_ahead(
    shown: &HostTexture,
    size: [u32; 2],
    format: DXGI_FORMAT,
    current: u64,
    evidence: &'static runtime::Evidence,
) {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| crate::optimization("LARP_NR_AHEAD")) || !super::has_context() {
        return;
    }
    // SAFETY: a live resource.
    let desc = unsafe { shown.texture.GetDesc() };
    let made = picture(desc.Format, crate::hdr::hdr_active())
        .filter(|p| valid_surface(&desc, size, format, *p))
        .map(|picture| Made { size, work: work_size(size, scale()), picture });
    let mut ahead = held(&AHEAD);
    let Some(made) = ahead.due(made, current) else { return };
    if !room_ahead(crate::cardmem::fresh_figures()) {
        tracing::info!("DLSS neural rendering: not made ahead, the card has less than 2 GB to spare");
        return;
    }
    ahead.busy = true;
    drop(ahead);
    let thread = crate::pipeline::worker_builder()
        .name("larp-nr-ahead".into())
        .spawn(move || make_ahead(made, format, evidence));
    if let Err(error) = thread {
        tracing::warn!(%error, "DLSS neural rendering: no thread to make it ahead on");
        held(&AHEAD).busy = false;
    }
}

/// Makes everything for `made` and hands it to the presenter once the card
/// has run the list that makes the feature. NGX is called under its lock and
/// the list is sent under the submission lock, as from the presenter.
fn make_ahead(made: Made, format: DXGI_FORMAT, evidence: &'static runtime::Evidence) {
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            if std::thread::panicking() {
                give_up("Panicked while it was made ahead".into());
            }
            held(&AHEAD).busy = false;
        }
    }
    // (Dropped last: until then the presenter makes nothing of its own.)
    let _done = Done;
    let start = Instant::now();
    let Some(host) = crate::host::host() else { return };
    let mut state = State::new(host);
    if let Some(s) = &mut state {
        if takes(&host.device, made.picture) {
            make(host, s, made, format, evidence);
        }
        while s.reap() < s.sent {
            std::thread::sleep(Duration::from_millis(1));
        }
        // Nothing of it runs until the first evaluation: a run that ends
        // before then did not end in the backend.
        s.unmark();
    }
    let mut presenter = held(&STATE);
    if presenter.state.is_none()
        && asked()
        && PAUSE.load(Relaxed) == 0
        && GIVEN_UP.get().is_none()
        && state.as_ref().is_some_and(|s| s.feature.is_some())
    {
        NEEDS_CLEANUP.store(true, Relaxed);
        presenter.state = state.take();
        tracing::info!(
            ms = start.elapsed().as_millis() as u64,
            "DLSS neural rendering: made ahead, before the first frame with depth and motion vectors (LARP_NR_AHEAD)"
        );
    }
    drop(presenter);
    // Not wanted any more, or not all of it could be made.
    while state.is_some() {
        release(&mut state);
    }
}

/// Called under the presenter lock. All consumers submit their reads to
/// the graphics queue before the next resolve can overwrite this surface.
/// Each consumer retains the resource to its own fence, including when
/// the next present changes dimensions or disables NR.
pub(crate) fn present(
    host: &Host,
    shown: &HostTexture,
    size: [u32; 2],
    format: DXGI_FORMAT,
) -> Option<Arc<HostTexture>> {
    start_session();
    if !asked() || CLOSED.load(Relaxed) || GIVEN_UP.get().is_some() || !crate::dlss::on() {
        if NEEDS_CLEANUP.load(Relaxed) || PAUSE.load(Relaxed) != 0 {
            let mut presenter = held(&STATE);
            if let Some(recovery) = &mut presenter.recovery {
                recovery.observe(crate::frame::current(), false, false);
            }
            presenter.stop();
        }
        return None;
    }
    let mut presenter = held(&STATE);
    let frame = crate::frame::current();
    let running = presenter.state.is_some();
    let forced_on = forced();
    if presenter.should_block_memory(
        forced_on,
        guardrails(),
        running,
        frame,
        crate::cardmem::pressure_level(),
        crate::cardmem::figures(),
        size,
        work_size(size, scale()),
    ) {
        pause(MEMORY);
        presenter.stop();
        return None;
    }
    let evidence = match runtime::check(host) {
        Ok(evidence) => evidence,
        Err(reason) => {
            give_up(reason.to_owned());
            presenter.stop();
            return None;
        }
    };
    if !forced_on && (evidence.blocked() || (PAUSE.load(Relaxed) == DIRECT && presenter.state.is_some())) {
        pause(DIRECT);
        presenter.stop();
        return None;
    }
    pause(0);
    if epoch() == 0 {
        static NEXT: AtomicU64 = AtomicU64::new(PENDING + 1);
        EPOCH
            .compare_exchange(PENDING, NEXT.fetch_add(1, Relaxed), Relaxed, Relaxed)
            .ok()?;
    }
    let _zone = larp_tracy::zone!("neural rendering: present");
    let mut enhanced = None;
    let start = Instant::now();
    NEEDS_CLEANUP.store(true, Relaxed);
    evaluate(
        host,
        shown,
        size,
        format,
        &mut presenter.state,
        evidence,
        &mut enhanced,
    );
    let blocked = PAUSE.load(Relaxed);
    if blocked != 0 {
        if blocked == MEMORY {
            presenter.recovery(frame, false).observe(frame, false, false);
        }
        presenter.stop();
        return None;
    }
    let guard = &presenter.state;
    let applied = if enhanced.is_some() {
        guard.as_ref().map_or(0, |s| s.resolution.applied.to_bits())
    } else {
        0
    };
    ACTIVE_SCALE.store(applied, Relaxed);
    if !asked() {
        enhanced = None;
        ACTIVE_SCALE.store(0, Relaxed);
    }
    if let Some(s) = guard.as_ref() {
        let count = EVALUATED.load(Relaxed);
        if enhanced.is_some() && (count == 1 || count.is_multiple_of(300)) {
            tracing::debug!(
                serial = s.last_serial,
                evaluated = count,
                no_guides = NO_INPUTS.load(Relaxed),
                unsupported = NOT_THIS_PICTURE.load(Relaxed),
                busy = BUSY.load(Relaxed),
                failures = FAILED.load(Relaxed),
                cpu_submit_us = start.elapsed().as_micros() as u64,
                "DLSS neural rendering: local submission statistics"
            );
        }
    }
    enhanced
}

fn evaluate(
    host: &Host,
    shown: &HostTexture,
    size: [u32; 2],
    format: DXGI_FORMAT,
    guard: &mut Option<State>,
    evidence: &'static runtime::Evidence,
    enhanced: &mut Option<Arc<HostTexture>>,
) {
    let current = epoch();
    if current == 0 {
        return;
    }
    let inputs = crate::dlssfg::peek_for_nr(current);
    if guard.is_none() && inputs.is_none() {
        NO_INPUTS.fetch_add(1, Relaxed);
        return ask_ahead(shown, size, format, current, evidence);
    }
    if guard.is_none() && held(&AHEAD).busy {
        // Shown as it is until the thread is done, not waited for.
        BUSY.fetch_add(1, Relaxed);
        return;
    }
    if guard.is_none() {
        *guard = State::new(host);
    }
    let Some(s) = guard.as_mut() else {
        give_up("no fence could be made".to_owned());
        return;
    };
    s.reap();
    if s.epoch != current {
        s.epoch = current;
        s.gap = true;
    }
    let applied = s.resolution.update(scale(), Instant::now());
    let Some(inputs) = inputs.filter(|i| fresh_dispatch(i.serial, s.last_serial)) else {
        return aside(s, &NO_INPUTS);
    };
    s.last_serial = inputs.serial;
    // SAFETY: a live resource.
    let desc = unsafe { shown.texture.GetDesc() };
    let hdr = crate::hdr::hdr_active();
    let kind = picture(desc.Format, hdr).filter(|p| valid_surface(&desc, size, format, *p));
    let Some(kind) = kind.filter(|p| {
        s.made_for.is_some_and(|m| m.picture == *p) || takes(&host.device, *p)
    }) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                format = desc.Format.0,
                hdr,
                mips = desc.MipLevels,
                samples = desc.SampleDesc.Count,
                "DLSS neural rendering: not applied to a picture of this kind (not one plain 8- or 10-bit \
                 image, or HDR other than HDR10); such frames are shown as they are (said once; counted)"
            );
        }
        return aside(s, &NOT_THIS_PICTURE);
    };
    let made = Made {
        size,
        work: work_size(size, applied),
        picture: kind,
    };
    if s.feature.is_none() || s.made_for != Some(made) {
        // Evaluated only once the list that makes the feature has run, so
        // this frame is shown as it is.
        return make(host, s, made, format, evidence);
    }
    apply(host, shown, s, made, inputs, evidence, enhanced)
}

/// A frame that is not evaluated: the model's history ends here.
fn aside(s: &mut State, counter: &AtomicU64) {
    counter.fetch_add(1, Relaxed);
    s.gap = true;
}

/// Makes what `s` does not have yet for `made`: our passes, the textures,
/// the session and the feature, that one on a list of its own.
fn make(host: &Host, s: &mut State, made: Made, format: DXGI_FORMAT, evidence: &runtime::Evidence) {
    let Made { size, work, picture: kind } = made;
    if s.pass.is_none() {
        match Pass::new(&host.device) {
            Ok(pass) => s.pass = Some(pass),
            Err(why) => return give_up(why),
        }
    }
    let tuning = Tuning::asked();
    if s.made_for != Some(made) {
        // Another picture or working size: the feature and the textures
        // are made again. Asked while the old textures are still resident
        // and counted, which they are let go for.
        let resident = s.made_for.filter(|_| s.textures.is_some());
        let fits = fits_budget(replacing(crate::cardmem::fresh_figures(), resident), size, work);
        s.retire_made();
        s.reap();
        if !fits && !forced() {
            return if guardrails() {
                pause(MEMORY)
            } else {
                give_up("Insufficient local GPU memory for Neural Rendering".into())
            };
        }
        let uav = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let textures = (|| {
            Ok::<_, String>(Textures {
                proxy: texture(host, work, PROXY_FORMAT, uav, PROXY_REST)?,
                model: texture(host, work, PROXY_FORMAT, uav, OUTPUT_REST)?,
                resolved: Arc::new(HostTexture::own(
                    texture(host, size, kind.store, uav, D3D12_RESOURCE_STATE_COMMON)?,
                    D3D12_RESOURCE_STATE_COMMON.0 as u32,
                )),
            })
        })();
        match textures {
            Ok(textures) => {
                s.textures = Some(textures);
                s.made_for = Some(made);
            }
            Err(why) => return give_up(why),
        }
    }
    if s.feature.is_none() {
        if !s.mark(evidence) {
            return;
        }
        if s.session.is_none() {
            match runtime::Backend::open(host) {
                Ok(Some(session)) => s.session = Some(Arc::new(session)),
                Ok(None) => return pause(DIRECT),
                Err(why) => return give_up(why),
            }
        }
        let mut inner = match runtime::Feature::prepare(s.session.as_ref().unwrap(), |map| {
            configure_creation(map, work, &tuning)
        }) {
            Ok(feature) => feature,
            Err(why) => return give_up(why.into()),
        };
        host.log_video_memory("right before the DLSS neural rendering feature is made");
        let mut result = 0;
        let ran = s.run(host, |list| result = inner.create(list));
        host.log_video_memory("right after the DLSS neural rendering feature is made");
        // (Dropped behind the list that may name it: the map and, if one
        // was made, the feature.)
        let feature = Feature {
            inner: Arc::new(inner),
            made_at: s.sent,
            fresh: true,
        };
        if !ran || !succeeded(result) || !feature.inner.created() {
            s.retire(Box::new(feature));
            return give_up(if result == runtime::OUT_OF_DATE {
                runtime::UPDATE.into()
            } else if ran {
                feature_creation_error(result)
            } else {
                "the list that makes the feature did not run".to_owned()
            });
        }
        FEATURES.fetch_add(1, Relaxed);
        tracing::info!(
            picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
            model = format_args!("{}x{}", work[0], work[1]),
            hdr10 = kind.hdr,
            ?tuning,
            "DLSS neural rendering: feature made (experimental; evaluated from the next frame with depth and motion \
             vectors on)"
        );
        s.feature = Some(feature);
        s.gap = true;
    }
}

/// Evaluates the frame with what [`make`] made, on a list of ours.
fn apply(
    host: &Host,
    shown: &HostTexture,
    s: &mut State,
    Made { size, work, picture: kind }: Made,
    inputs: crate::dlssfg::NrInputs,
    evidence: &runtime::Evidence,
    enhanced: &mut Option<Arc<HostTexture>>,
) {
    let tuning = Tuning::asked();
    let finished = s.reap();
    let next = s.sent + 1;
    if !slot_available(next, finished) {
        // This frame's views take the slot of the list sent `VIEW_RING`
        // lists before it, which has not run yet.
        return aside(s, &BUSY);
    }
    if !s.mark(evidence) {
        return;
    }
    let (Some(feature), Some(textures)) = (s.feature.as_ref(), s.textures.as_ref()) else {
        return;
    };
    if feature.made_at > finished {
        // The list that makes the feature has not run yet.
        s.gap = true;
        return;
    }
    // (Shares of our own: the list names them, and `s` runs it.)
    let textures = Textures {
        proxy: textures.proxy.clone(),
        model: textures.model.clone(),
        resolved: textures.resolved.clone(),
    };
    let Some(pass) = s.pass.clone() else {
        return;
    };
    let inner = feature.inner.clone();
    let frame = Frame {
        textures: &textures,
        inputs: &inputs,
        size: work,
        reset: inputs.reset || feature.fresh || s.gap,
    };
    let constants = Constants {
        mode: 0,
        hdr: u32::from(kind.hdr),
        src_srgb: u32::from(kind.srgb_view),
        same_size: u32::from(work == size),
        src: size,
        work,
        white: crate::hdr::scene_paper_white(),
        max_ratio: MAX_RATIO,
        pad: [0.0; 2],
    };
    // Each frame's descriptors in a slot of the ring of its own.
    let slot = (next % u64::from(VIEW_RING)) as u32 * VIEWS_PER_FRAME;
    let (proxy, model, resolved) = (&textures.proxy, &textures.model, &textures.resolved.texture);
    let picture_view = Some((&shown.texture, kind.view));
    let mut result = None;
    let mut timer = s.timer.take();
    let sample = timer.as_ref().filter(|t| t.sample(EVALUATED.load(Relaxed)));
    let ran = s.run(host, |list| {
        if let Some(t) = sample {
            t.mark(list, 0);
        }
        let (read, unread) =
            crate::barriers::bracket(shown, crate::barriers::ACCESS_SHADER_RESOURCE);
        // SAFETY: an open list of ours; the title's picture, bracketed to
        // where a shader reads it; our textures, at rest before and after.
        unsafe {
            crate::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(
                proxy,
                PROXY_REST,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            )]);
            pass.dispatch(
                list,
                slot,
                [picture_view, None, None],
                (proxy, PROXY_FORMAT),
                &Constants {
                    same_size: u32::from(work == size && encode_one_tap()),
                    ..constants
                },
                work,
            );
            list.ResourceBarrier(&[transition(
                proxy,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                PROXY_REST,
            )]);
        }
        if let Some(t) = sample {
            t.mark(list, 1);
        }
        let evaluated = inner.evaluate(list, |map| set_evaluation(map, &frame, &tuning));
        if let Some(t) = sample {
            t.mark(list, 2);
        }
        result = Some(evaluated);
        let ok = succeeded(evaluated);
        // SAFETY: as above. NGX's evaluation set state of its own on the
        // list: the dispatch sets everything it uses again.
        unsafe {
            if ok {
                let read_back = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
                list.ResourceBarrier(&[
                    transition(model, OUTPUT_REST, read_back),
                    transition(resolved, D3D12_RESOURCE_STATE_COMMON, OUTPUT_REST),
                ]);
                pass.dispatch(
                    list,
                    slot + 4,
                    [
                        picture_view,
                        Some((proxy, PROXY_FORMAT)),
                        Some((model, PROXY_FORMAT)),
                    ],
                    (resolved, kind.store),
                    &Constants {
                        mode: 1,
                        ..constants
                    },
                    size,
                );
                list.ResourceBarrier(&[
                    transition(model, read_back, OUTPUT_REST),
                    transition(resolved, OUTPUT_REST, D3D12_RESOURCE_STATE_COMMON),
                ]);
            }
            crate::barriers::record_textures(list, &unread);
        }
        if let Some(t) = sample {
            t.mark(list, 3);
        }
    });
    if ran
        && sample.is_some()
        && let Some(t) = &mut timer
    {
        t.submitted(s.sent, inputs.serial);
    }
    s.timer = timer;
    match result {
        Some(code) if ran && succeeded(code) => {
            *enhanced = Some(textures.resolved.clone());
            EVALUATED.fetch_add(1, Relaxed);
            s.failures = 0;
            s.gap = false;
            if let Some(feature) = s.feature.as_mut() {
                feature.fresh = false;
            }
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::info!(
                    picture = format_args!("{}x{} format {}", size[0], size[1], kind.store.0),
                    depth = ?frame_region(&frame, false),
                    motion_vectors = ?frame_region(&frame, true),
                    "DLSS neural rendering: the first frame was evaluated"
                );
            }
        }
        refused => {
            FAILED.fetch_add(1, Relaxed);
            s.failures += 1;
            s.gap = true;
            if let Some(code) = refused.filter(|_| s.failures == 1) {
                tracing::warn!(
                    result = format_args!("{code:#x}"),
                    "DLSS neural rendering: NGX refused an evaluation; the frame is shown as it is"
                );
            }
            if refused == Some(runtime::OUT_OF_DATE) {
                give_up(runtime::UPDATE.into());
            } else if s.failures >= GIVE_UP_AFTER {
                give_up(match refused {
                    Some(code) => {
                        format!("NGX refused {GIVE_UP_AFTER} evaluations in a row (last {code:#x})")
                    }
                    None => format!("{GIVE_UP_AFTER} lists in a row did not run"),
                });
            }
        }
    }
    // Until that list has run: the frame's guides, our textures, and the
    // unmodified title picture it reads.
    s.retire(Box::new((
        inputs.hold,
        inputs.depth,
        inputs.vectors,
        textures,
        Held(Some(shown.texture.clone())),
    )));
}

/// The part of a frame's depth (or motion vector) texture it uses, for the log.
fn frame_region(frame: &Frame, vectors: bool) -> [u32; 2] {
    let (used, texture) = if vectors {
        (frame.inputs.vectors_size, &frame.inputs.vectors)
    } else {
        (frame.inputs.render, &frame.inputs.depth)
    };
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    guide_region(used, [desc.Width as u32, desc.Height])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_are_the_models_defaults_until_asked() {
        assert_eq!(Tuning::asked(), Tuning::DEFAULT);
        for (of, value) in [
            (Level::Intensity, 0.35),
            (Level::Structure, 0.0),
            (Level::Tone, 7.0),
            (Level::Skin, 0.5),
        ] {
            ask_level(of, Some(value));
        }
        let want = Tuning { intensity: 0.35, local_structure: 0.0, local_tone: 1.0, skin_structure: 0.5, ..Tuning::DEFAULT };
        assert_eq!(Tuning::asked(), want);
        ask_level(Level::Skin, Some(-1.0));
        assert_eq!(Tuning::asked().skin_structure, -1.0);
        ask_level(Level::Intensity, Some(f64::NAN));
        for of in [Level::Structure, Level::Tone, Level::Skin] {
            ask_level(of, None);
        }
        assert_eq!(Tuning::asked(), Tuning::DEFAULT);
        ask_preset(Some(2));
        ask_style(Some(1));
        assert_eq!((Tuning::asked().preset, Tuning::asked().style), (2, 1));
        ask_preset(Some(9));
        ask_style(Some(9));
        assert_eq!((Tuning::asked().preset, Tuning::asked().style), (3, 3));
        ask_preset(None);
        ask_style(None);
        assert_eq!(Tuning::asked(), Tuning::DEFAULT);
    }

    #[test]
    fn direct_route_is_allowed_unless_turned_off() {
        for value in [None, Some(""), Some("1"), Some(" 1 "), Some("true"), Some("on")] {
            assert!(direct_override(value));
        }
        assert!(!direct_override(Some("0")));
        assert!(!direct_override(Some(" 0 ")));
        assert!(DIRECT_PAUSE.contains("LARP_NR_DIRECT_LEGACY=1"));
        assert!(DIRECT_PAUSE.chars().count() <= 74, "one F10 row");
    }

    #[test]
    fn the_session_folder_is_the_named_one_only_if_that_is_absolute() {
        let (user, local) = (std::env::temp_dir().join("user"), std::env::temp_dir().join("local"));
        let of = |user: Option<&str>, local: Option<&PathBuf>| session_dir(user.map(Into::into), local.map(Into::into));
        assert_eq!(of(user.to_str(), Some(&local)), Some(user.join("cache")));
        assert_eq!(of(user.to_str(), None), Some(user.join("cache")));
        for nothing in [None, Some(""), Some("data")] {
            assert_eq!(of(nothing, Some(&local)), Some(local.join("LARP")), "{nothing:?}");
            assert_eq!(of(nothing, None), None);
        }
    }

    fn with_marker(test: impl FnOnce(PathBuf)) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nr-run-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let marker = dir.join("nr-session.lock");
        test(marker.clone());
        fs::remove_file(marker.with_extension("owner")).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn interrupted_session_is_consumed_once_and_only_by_the_owner() {
        with_marker(|path| {
            let acquire = || Run::acquire(path.clone(), "build");
            let mut live = acquire().unwrap();
            assert!(live.start().unwrap());
            assert!(!path.exists());
            live.arm("route=signed").unwrap();
            assert!(acquire().is_err());
            live.exit(1).unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                "build=build\nroute=signed\n"
            );
            drop(live);
            let mut interrupted = acquire().unwrap();
            assert!(!interrupted.start().unwrap());
            assert!(interrupted.arm("toggle").is_err());
            assert!(!path.exists());
            assert!(acquire().is_err());
            drop(interrupted);
            let mut next = acquire().unwrap();
            assert!(next.start().unwrap());
            next.arm("first").unwrap();
            next.disarm().unwrap();
            next.arm("second").unwrap();
            next.exit(0).unwrap();
            next.exit(0).unwrap();
            assert!(!path.exists());
            assert!(next.arm("late").is_err());
        });
    }

    #[test]
    fn torn_busy_and_unwritable_markers_fail_closed() {
        with_marker(|path| {
            let acquire = || Run::acquire(path.clone(), "build").unwrap();
            let mut run = acquire();
            assert!(run.start().unwrap());
            fs::write(&path, []).unwrap();
            assert!(run.arm("cannot overwrite").is_err());
            assert!(!run.armed);
            drop(run);
            let busy = OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap();
            let mut run = acquire();
            assert!(run.start().is_err());
            assert!(run.arm("busy").is_err());
            drop((busy, run));
            assert!(!acquire().start().unwrap());
            assert!(!path.exists());
            let mut run = acquire();
            assert!(run.start().unwrap());
            run.arm("ok").unwrap();
            let busy = OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap();
            assert!(run.exit(0).is_err());
            assert!(run.armed && !run.admitted);
            drop(busy);
            run.exit(0).unwrap();
            assert!(!path.exists());
        });
    }

    #[test]
    fn failed_write_leaves_evidence_but_never_arms_a_backend() {
        with_marker(|path| {
            let mut run = Run::acquire(path.clone(), "build").unwrap();
            assert!(run.start().unwrap());
            let result = run.persist(|file| {
                file.write_all(b"partial")?;
                Err(io::Error::other("simulated write failure"))
            });
            assert!(result.is_err() && !run.armed);
            run.exit(0).unwrap();
            assert_eq!(fs::read(&path).unwrap(), b"partial");
            drop(run);
            let mut next = Run::acquire(path, "build").unwrap();
            assert!(!next.start().unwrap());
            assert!(!next.admitted);
        });
    }

    #[test]
    fn clean_close_serializes_with_rearm() {
        with_marker(|path| {
            let run = Mutex::new(Run::acquire(path.clone(), "build").unwrap());
            assert!(held(&run).start().unwrap());
            std::thread::scope(|scope| {
                scope.spawn(|| held(&run).exit(0).unwrap());
                scope.spawn(|| {
                    let _ = held(&run).arm("race");
                });
            });
            assert!(!path.exists());
            assert!(held(&run).arm("late").is_err());
        });
    }

    #[test]
    fn made_ahead_once_for_an_activation_after_steady_presents_of_one_picture() {
        let picture = |format| picture(DXGI_FORMAT(format), false).unwrap();
        let of = |size, format| Some(Made { size, work: size, picture: picture(format) });
        let (a, b) = (of([128, 128], 24), of([256, 128], 24));
        let mut ahead = Ahead::NEW;
        for _ in 1..AHEAD_AFTER {
            assert_eq!(ahead.due(a, 2), None);
        }
        // Another picture, or one not taken, starts the count again.
        assert_eq!(ahead.due(b, 2), None);
        assert_eq!(ahead.due(None, 2), None);
        for _ in 1..AHEAD_AFTER {
            assert_eq!(ahead.due(a, 2), None);
        }
        assert_eq!(ahead.due(a, 2), a);
        // Decided for this activation, whatever comes of it.
        for _ in 0..2 * AHEAD_AFTER {
            assert_eq!(ahead.due(a, 2), None);
        }
        // Turned off and on again: not beside a thread still at work.
        ahead.busy = true;
        assert_eq!(ahead.due(a, 3), None);
        ahead.busy = false;
        assert_eq!(ahead.due(a, 3), a);
        // A picture that is not taken never starts it.
        let mut ahead = Ahead::NEW;
        assert!((0..2 * AHEAD_AFTER).all(|_| ahead.due(None, 2).is_none()));
    }

    #[test]
    fn made_ahead_only_with_room_on_the_card() {
        let budget = 14 << 30;
        assert!(room_ahead(figures(budget, 4 << 30)));
        assert!(!room_ahead(figures(budget, budget - AHEAD_ROOM)));
        assert!(!room_ahead(figures(0, 0)));
        assert!(!room_ahead(None));
    }

    #[test]
    fn the_marker_can_be_taken_away_and_written_again_in_one_run() {
        with_marker(|path| {
            let mut run = Run::acquire(path.clone(), "build").unwrap();
            assert!(run.start().unwrap());
            // Made ahead, then nothing of it runs until the world.
            run.arm("ahead").unwrap();
            run.disarm().unwrap();
            assert!(!path.exists());
            run.disarm().unwrap();
            run.arm("first evaluation").unwrap();
            assert!(path.exists());
            run.exit(0).unwrap();
            assert!(!path.exists());
        });
    }

    fn figures(budget: u64, used: u64) -> Option<crate::cardmem::Figures> {
        Some(crate::cardmem::Figures {
            system: budget + 1,
            budget,
            used,
        })
    }

    fn presenter() -> Presenter {
        Presenter {
            state: None,
            recovery: None,
            resumed: None,
            relapses: 0,
            card_strain: Strain::NEW,
            level_strain: Strain::NEW,
        }
    }

    #[test]
    fn recovery_requires_distinct_good_frames_and_room_for_the_current_size() {
        let mut p = presenter();
        let size = [128, 128];
        let need = 128 * 128 * 12;
        // Room to resume on a 16 GiB card, but above its target: the full
        // RESUME_FRAMES, not the quick count.
        let big = 16 << 30;
        let fit = figures(big, big - (need + RESUME_MARGIN + 1));
        assert!(!under_target(fit));
        let last = u64::from(RESUME_FRAMES);
        assert!(!p.memory_blocked(false, 0, 2, None, size, size));
        assert!(!p.memory_blocked(false, 0, 2, figures(1, 1), size, size));
        // Not yet running: any crossing of the budget keeps NR from starting.
        assert!(p.memory_blocked(false, 0, 2, figures(1, 2), size, size));
        for frame in 1..last {
            assert!(p.memory_blocked(false, frame, 2, fit, size, size));
            assert!(p.memory_blocked(false, frame, 2, fit, size, size));
        }
        assert_eq!(u64::from(p.recovery.as_ref().unwrap().good), last - 1);
        // Streaming pressure on a card short of room starts the count again.
        let short = figures(RESUME_MARGIN, 1);
        assert!(p.memory_blocked(false, last, 3, short, size, size));
        assert_eq!(p.recovery.as_ref().unwrap().good, 0);
        // Room for the textures alone, with no margin, is not enough to resume.
        for bad in [None, figures(0, 0), figures(1, 1), figures(need, 1), figures(need + 1, 1), short] {
            assert!(p.memory_blocked(false, last + 1, 2, bad, size, size));
        }
        assert!(p.memory_blocked(false, last + 2, 2, fit, [256, 128], size));
        assert_eq!(p.recovery.as_ref().unwrap().good, 0);
        // While the paused textures are still being let go, nothing counts.
        assert!(p.memory_blocked(true, last + 3, 2, fit, size, size));
        assert_eq!(p.recovery.as_ref().unwrap().good, 0);
        // The streamed textures' pool at level 3 or 4 with the card's room to
        // spare counts as good: that pressure is not NR's.
        for frame in last + 4..2 * last + 3 {
            assert!(p.memory_blocked(false, frame, 3 + (frame % 2) as u32, fit, size, size));
        }
        assert!(!p.memory_blocked(false, 2 * last + 3, 2, fit, size, size));
        assert!(p.recovery.is_none());
    }

    #[test]
    fn room_is_looked_for_until_the_old_targets_are_gone() {
        assert!(room_within(Duration::ZERO, || true, || false));
        // It comes while they go...
        let mut asked = 0;
        assert!(room_within(Duration::from_secs(10), || {
            asked += 1;
            asked == 3
        }, || false));
        assert_eq!(asked, 3);
        // ...and is given up on soon after the last, or in the end.
        let began = Instant::now();
        assert!(!room_within(Duration::from_secs(60), || false, || true));
        assert!((ROOM_SETTLE..Duration::from_secs(30)).contains(&began.elapsed()));
        assert!(!room_within(Duration::from_millis(3), || false, || false));
    }

    #[test]
    fn the_new_targets_are_measured_against_the_budget() {
        let picture = [3840, 2160];
        let quality = 2.0 / 3.0;
        let need = 2560 * 1440 * TARGET_BYTES;
        // The 16 GB card that went 905 MB past its budget with NR still made,
        // the old targets (rendered at 2960x1664) held beside the new ones...
        let budget = 14_663 << 20;
        let used = 13_170 << 20;
        assert!(!targets_fit(figures(budget, used), picture, quality));
        assert!(targets_fit(figures(budget, used), [1920, 1080], quality));
        // ...and let go of first: NR stays, but for targets of the full size.
        let used = used - 2960 * 1664 * TARGET_BYTES;
        assert!(targets_fit(figures(budget, used), picture, quality));
        assert!(!targets_fit(figures(budget, used), picture, 1.0));
        assert!(targets_fit(figures(budget, budget - need), picture, quality));
        assert!(!targets_fit(figures(budget, budget - need + 1), picture, quality));
        assert!(targets_fit(None, picture, quality));
    }

    #[test]
    fn running_nr_rides_out_short_pressure_and_pauses_on_lasting_or_severe() {
        let size = [128, 128];
        let need = 128 * 128 * 12;
        let budget = 13 << 30;
        // Leo's RTX 5070 Ti: 12.3 of a 13.1 GB budget, the in-game phone
        // raising the streaming level to 3 for well over 150 frames.
        let phone = figures(budget, budget - (800 << 20));
        let mut p = presenter();
        for frame in 0..1000 {
            assert!(!p.memory_blocked(true, frame, 3, phone, size, size));
            assert!(!p.memory_blocked(true, frame, 4, phone, size, size));
        }
        assert!(p.recovery.is_none());

        // Hovering at the budget (Toxik's RTX 50): crossings within the
        // slack, or past it for fewer than CARD_FRAMES in a row, never tear
        // NR down.
        let wobble = figures(budget, budget + OVER_SLACK);
        let over = figures(budget, budget + OVER_SLACK + 1);
        let calm = figures(budget, budget - (100 << 20));
        let card = u64::from(CARD_FRAMES);
        for round in 0..100u64 {
            let at = 1000 + round * card;
            for frame in at..at + card - 1 {
                assert!(!p.memory_blocked(true, frame, 0, over, size, size));
            }
            assert!(!p.memory_blocked(true, at + card - 1, 0, wobble, size, size));
        }
        assert!(p.recovery.is_none());
        // A repeated look in one frame counts that frame once; the
        // CARD_FRAMES-th frame in a row past the slack pauses.
        let at = 1000 + 100 * card;
        for _ in 0..2 * card {
            assert!(!p.memory_blocked(true, at, 0, over, size, size));
        }
        for frame in at + 1..at + card - 1 {
            assert!(!p.memory_blocked(true, frame, 0, over, size, size));
        }
        assert!(p.memory_blocked(true, at + card - 1, 0, over, size, size));
        assert!(p.recovery.is_some());
        let at = at + card;
        // While paused, the textures still being let go never count as good.
        assert!(p.memory_blocked(true, at, 0, calm, size, size));
        assert_eq!(p.recovery.as_ref().unwrap().good, 0);

        // Streaming pressure on a card short of room: the LEVEL_FRAMES-th
        // frame in a row pauses.
        let level = u64::from(LEVEL_FRAMES);
        let mut p = presenter();
        for frame in 0..level - 1 {
            assert!(!p.memory_blocked(true, frame, 3, calm, size, size));
        }
        assert!(!p.memory_blocked(true, level - 1, 2, calm, size, size));
        for frame in level..2 * level - 1 {
            assert!(!p.memory_blocked(true, frame, 3, calm, size, size));
        }
        assert!(p.memory_blocked(true, 2 * level - 1, 3, calm, size, size));

        // Far past the budget pauses at once.
        let mut p = presenter();
        assert!(!p.memory_blocked(true, 0, 0, figures(budget, budget + SEVERE_OVER), size, size));
        let mut p = presenter();
        assert!(p.memory_blocked(true, 0, 0, figures(budget, budget + SEVERE_OVER + 1), size, size));
        assert!(!over_by(figures(0, 1), 0));
        assert!(!over_by(None, 0));
        assert!(!roomy(None) && !roomy(figures(0, 0)));

        // Resuming wants the margin past the textures' need, so making them
        // again cannot put the card straight back at its budget.
        assert!(!fits_to_resume(figures(need + RESUME_MARGIN - 1, 0), size, size));
        assert!(fits_to_resume(figures(need + RESUME_MARGIN, 0), size, size));
        assert!(fits_budget(figures(need + 1, 0), size, size));
        assert!(!fits_to_resume(None, size, size));
    }

    #[test]
    fn opening_the_phone_rides_out_its_transient_bump_and_lasting_pressure_still_pauses() {
        let size = [2560, 1440];
        let budget = 13_100 << 20;
        // Leo's 16 GB card at 12.3 of a 13.1 GB budget; opening the phone
        // makes its pictures and targets: up to 250 MB past the budget for
        // CARD_FRAMES - 1 frames (the card past its target holds the level
        // at 2), the pool's refusals then raising the level to 4 with the
        // card short of room for LEVEL_FRAMES - 1, then back.
        let calm = figures(budget, 12_300 << 20);
        let bump = figures(budget, budget + SEVERE_OVER - (6 << 20));
        let tight = figures(budget, budget - (100 << 20));
        let mut p = presenter();
        let mut frame = 0;
        for _ in 0..20 {
            for _ in 1..CARD_FRAMES {
                assert!(!p.memory_blocked(true, frame, 2, bump, size, size), "phone bump at {frame}");
                frame += 1;
            }
            for _ in 1..LEVEL_FRAMES {
                assert!(!p.memory_blocked(true, frame, 4, tight, size, size), "phone load at {frame}");
                frame += 1;
            }
            for _ in 0..30 {
                assert!(!p.memory_blocked(true, frame, 3, calm, size, size));
                frame += 1;
            }
        }
        assert!(p.recovery.is_none());

        // The same bump lasting CARD_FRAMES pauses; a genuine OOM pauses at once.
        for n in 1..=CARD_FRAMES {
            assert_eq!(p.memory_blocked(true, frame, 0, bump, size, size), n == CARD_FRAMES);
            frame += 1;
        }
        let mut p = presenter();
        assert!(p.memory_blocked(true, 0, 0, figures(budget, budget + SEVERE_OVER + 1), size, size));
        assert!(p.recovery.as_ref().unwrap().slow);
        // Not yet running: any pressure keeps NR from starting.
        let mut p = presenter();
        assert!(p.memory_blocked(false, 0, 0, figures(budget, budget + 1), size, size));
    }

    #[test]
    fn a_clean_pause_resumes_quickly_and_a_severe_or_repeated_one_waits_longest() {
        let size = [2560, 1440];
        let budget = 13_100 << 20;
        let calm = figures(budget, 12_300 << 20);
        let over = figures(budget, budget + OVER_SLACK + 1);
        // Room to resume, but above the target: no quick count.
        let near = figures(budget, budget - (RESUME_MARGIN + texture_bytes(size, size) + (1 << 20)));
        assert!(under_target(calm) && !under_target(near) && fits_to_resume(near, size, size));
        assert!(!under_target(None) && !under_target(figures(0, 0)));

        let mut p = presenter();
        let mut frame = 0;
        let pause = |p: &mut Presenter, frame: &mut u64, memory: Option<crate::cardmem::Figures>| {
            while !p.memory_blocked(true, *frame, 0, memory, size, size) {
                *frame += 1;
            }
            *frame += 1;
        };
        let resume = |p: &mut Presenter, frame: &mut u64, memory: Option<crate::cardmem::Figures>| {
            let from = *frame;
            while p.memory_blocked(false, *frame, 0, memory, size, size) {
                *frame += 1;
            }
            *frame += 1;
            *frame - from
        };
        // A soft pause, the card cleanly under its target again: 75 frames.
        pause(&mut p, &mut frame, over);
        assert_eq!(WAITING.load(Relaxed), u32::from(QUICK_FRAMES));
        assert!(!p.recovery.as_ref().unwrap().slow);
        assert_eq!(resume(&mut p, &mut frame, calm), u64::from(QUICK_FRAMES));
        assert_eq!(p.resumed, Some(frame - 1));
        // Paused again within THRASH_FRAMES of that resume: 300.
        pause(&mut p, &mut frame, over);
        assert!(p.recovery.as_ref().unwrap().slow);
        assert_eq!(WAITING.load(Relaxed), u32::from(SLOW_FRAMES));
        assert_eq!(resume(&mut p, &mut frame, calm), u64::from(SLOW_FRAMES));
        // Consecutive relapse doubles the wait (600 frames).
        pause(&mut p, &mut frame, over);
        assert_eq!(WAITING.load(Relaxed), u32::from(SLOW_FRAMES * 2));
        assert_eq!(resume(&mut p, &mut frame, calm), u64::from(SLOW_FRAMES * 2));
        // Long after: quick again; a frame above the target restarts the
        // clean count, and room alone resumes after RESUME_FRAMES.
        frame += THRASH_FRAMES + 1;
        pause(&mut p, &mut frame, over);
        assert!(!p.recovery.as_ref().unwrap().slow);
        for _ in 0..QUICK_FRAMES - 1 {
            assert!(p.memory_blocked(false, frame, 0, calm, size, size));
            frame += 1;
        }
        assert!(p.memory_blocked(false, frame, 0, near, size, size));
        assert_eq!(p.recovery.as_ref().unwrap().clean, 0);
        frame += 1;
        let remaining = u64::from(RESUME_FRAMES - QUICK_FRAMES);
        assert_eq!(resume(&mut p, &mut frame, near), remaining);
        // Any frame without room starts every count again.
        frame += THRASH_FRAMES + 1;
        pause(&mut p, &mut frame, over);
        for _ in 0..QUICK_FRAMES - 1 {
            assert!(p.memory_blocked(false, frame, 0, calm, size, size));
            frame += 1;
        }
        assert!(p.memory_blocked(false, frame, 0, over, size, size));
        let r = p.recovery.as_ref().unwrap();
        assert_eq!((r.good, r.clean), (0, 0));
        frame += 1;
        assert_eq!(resume(&mut p, &mut frame, calm), u64::from(QUICK_FRAMES));
        // F10 names the wait in one row.
        assert!(format!("Paused for GPU memory. Waiting for {SLOW_FRAMES} frames with room to spare.").len() <= 74);
    }

    #[test]
    fn a_resize_is_not_charged_for_the_textures_it_replaces() {
        let old = Made {
            size: [128, 128],
            work: [128, 128],
            picture: picture(PROXY_FORMAT, false).unwrap(),
        };
        let held = texture_bytes(old.size, old.work);
        let bigger = [256, 128];
        let need = texture_bytes(bigger, bigger);
        // Free room covers the new set only once the old one is counted out.
        let memory = figures(need + held, held + 1);
        assert!(!fits_budget(memory, bigger, bigger));
        assert!(fits_budget(replacing(memory, Some(old)), bigger, bigger));
        assert_eq!(replacing(memory, None).map(|f| f.used), Some(held + 1));
        assert_eq!(replacing(figures(1, 0), Some(old)).map(|f| f.used), Some(0));
        assert!(replacing(None, Some(old)).is_none());
    }

    #[test]
    fn repeated_presents_cannot_evaluate_the_same_guides() {
        assert!(!fresh_dispatch(0, 1));
        assert!(!fresh_dispatch(7, 7));
        assert!(fresh_dispatch(8, 7));
    }

    #[test]
    fn failure_snapshot_skips_busy_session_and_unlocks_before_reporting() {
        let lock = Mutex::new(17);
        let held = lock.lock().unwrap();
        assert_eq!(try_snapshot(&lock, |n| *n), None);
        drop(held);
        assert_eq!(try_snapshot(&lock, |n| *n), Some(17));
        assert!(lock.try_lock().is_ok());
    }

    #[test]
    fn removed_device_never_retires_work_or_returns_a_reusable_fence() {
        let mut retiring = vec![(1, "feature"), (2, "textures")];
        assert_eq!(reap_completed(u64::MAX, &mut retiring), None);
        assert_eq!(retiring, [(1, "feature"), (2, "textures")]);
        assert_eq!(reap_completed(1, &mut retiring), Some(1));
        assert_eq!(retiring, [(2, "textures")]);
        assert_eq!(
            reap_completed(u64::MAX - 1, &mut retiring),
            Some(u64::MAX - 1)
        );
        assert!(retiring.is_empty());
    }

    #[test]
    fn descriptor_reuse_waits_for_the_actual_fence() {
        let n = u64::from(VIEW_RING);
        assert!(slot_available(n, 0));
        assert!(!slot_available(n + 1, 0));
        assert!(slot_available(n + 1, 1));
        assert!(!slot_available(2 * n + 1, n));
    }

    #[test]
    fn bad_surfaces_and_insufficient_budget_bypass_the_model() {
        let size = [1920, 1080];
        let kind = picture(PROXY_FORMAT, false).unwrap();
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: 1920,
            Height: 1080,
            MipLevels: 1,
            DepthOrArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Format: PROXY_FORMAT,
            ..Default::default()
        };
        assert!(valid_surface(&desc, size, PROXY_FORMAT, kind));
        assert!(!valid_surface(&desc, [1280, 720], PROXY_FORMAT, kind));
        assert!(!valid_surface(&desc, size, DXGI_FORMAT(24), kind));
        for height in [0, 1, 63] {
            let tiny = D3D12_RESOURCE_DESC {
                Height: height,
                ..desc
            };
            assert!(!valid_surface(&tiny, [1920, height], PROXY_FORMAT, kind));
        }
        desc.Flags = D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE;
        assert!(!valid_surface(&desc, size, PROXY_FORMAT, kind));
        assert!(!fits_budget(None, size, size));
        assert!(!fits_budget(figures(4, 8), size, size));
        assert!(fits_budget(figures(1 << 30, 0), size, size));
    }

    #[test]
    fn pictures_are_taken_in_8_or_10_bits_and_hdr10_in_10() {
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
            DXGI_FORMAT_R10G10B10A2_TYPELESS, DXGI_FORMAT_R10G10B10A2_UNORM,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
        };
        for format in [
            DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            DXGI_FORMAT_R10G10B10A2_UNORM,
        ] {
            let kind = picture(format, false).expect("an SDR picture");
            assert_eq!(
                (kind.view, kind.store, kind.srgb_view, kind.hdr),
                (format, format, false, false)
            );
        }
        // An sRGB view decodes itself. Resolve to a plain UNORM texture.
        let kind = picture(DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, false).unwrap();
        assert_eq!(
            (kind.view, kind.store, kind.srgb_view),
            (
                DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
                DXGI_FORMAT_R8G8B8A8_UNORM,
                true
            )
        );
        let kind = picture(DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, false).unwrap();
        assert_eq!(kind.store, DXGI_FORMAT_B8G8R8A8_UNORM);
        assert_eq!(
            picture(DXGI_FORMAT_R8G8B8A8_TYPELESS, false).unwrap().view,
            DXGI_FORMAT_R8G8B8A8_UNORM
        );
        // HDR10 is PQ in 10 bits; an 8-bit picture in an HDR10 swap chain
        // is not one the passes know how to read.
        let kind = picture(DXGI_FORMAT_R10G10B10A2_TYPELESS, true).expect("an HDR10 picture");
        assert_eq!((kind.view, kind.hdr), (DXGI_FORMAT_R10G10B10A2_UNORM, true));
        assert_eq!(picture(DXGI_FORMAT_R8G8B8A8_UNORM, true), None);
        assert_eq!(picture(DXGI_FORMAT_R16G16B16A16_FLOAT, false), None);
        assert_eq!(
            picture(DXGI_FORMAT_R16G16B16A16_FLOAT, true),
            None,
            "scRGB is shown as it is"
        );
    }

    #[test]
    fn the_working_size_is_even_and_never_tiny() {
        assert_eq!(work_size([3840, 2160], 1.0), [3840, 2160]);
        assert_eq!(work_size([3840, 2160], 0.75), [2880, 1620]);
        assert_eq!(work_size([3840, 2160], 0.5), [1920, 1080]);
        assert_eq!(work_size([2560, 1440], 0.75), [1920, 1080]);
        assert_eq!(work_size([1366, 768], 0.75), [1024, 576]);
        assert_eq!(
            work_size([1365, 767], 1.0),
            [1365, 767],
            "the whole size as it is"
        );
        assert_eq!(work_size([1365, 767], 0.5), [682, 384]);
        assert_eq!(
            work_size([100, 40], 0.5),
            [64, 40],
            "64 a side, or the picture's own if smaller"
        );
    }

    #[test]
    fn quarter_scale_keeps_even_dimensions_and_the_model_minimum() {
        assert_eq!(nearest_scale(0.25), 0.25);
        assert_eq!(nearest_scale(0.6), 0.6);
        assert_eq!(nearest_scale(0.62), 0.6);
        assert_eq!([0.0, 0.1, 1.5].map(nearest_scale), [0.25, 0.25, 1.0]);
        assert_eq!(work_size([3840, 2160], 0.6), [2304, 1296]);
        assert_eq!(work_size([1920, 1080], 0.25), [480, 270]);
        assert_eq!(work_size([1366, 768], 0.25), [342, 192]);
        assert_eq!(work_size([320, 180], 0.25), [80, 64]);
        assert_eq!(work_size([64, 64], 0.25), [64, 64]);
    }

    #[test]
    fn scale_edits_coalesce_and_cancel() {
        let t = Instant::now();
        let mut r = Resolution::new(1.0);
        let mut set = |ms, v| r.update(v, t + Duration::from_millis(ms));
        assert_eq!(set(0, 0.75), 1.0);
        assert_eq!(set(100, 0.5), 1.0);
        assert_eq!(set(349, 0.5), 1.0);
        assert_eq!(set(350, 0.5), 0.5);
        assert_eq!(set(400, 1.0), 0.5);
        assert_eq!(set(500, 0.5), 0.5);
        assert_eq!(set(800, 1.0), 0.5);
    }

    #[test]
    fn feature_rejection_keeps_the_code_and_guidance_in_one_f10_row() {
        let message = failure_status(&feature_creation_error(0xbad00001));
        assert_eq!(
            message,
            "NR 0xbad00001. Check driver and Get Runtimes. Restart to retry."
        );
        assert!(message.chars().count() <= 74);
        assert!(failure_status(&"x".repeat(56)).contains("local log"));
    }

    #[test]
    fn the_status_names_the_model_resolution() {
        assert_eq!(scale_name(1.0), "100% resolution");
        assert_eq!(scale_name(0.75), "75% resolution");
        assert_eq!(scale_name(0.5), "50% resolution");
        assert_eq!(scale_name(0.25), "25% resolution");
    }

    #[test]
    fn the_passes_compile() {
        let code = crate::host::compile(
            SHADER,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
        )
        .unwrap_or_else(|e| panic!("neural rendering's shader failed to compile: {e}"));
        assert!(code.len() > 64, "bytecode unexpectedly tiny");
    }

    #[test]
    fn at_the_same_size_the_four_taps_are_the_pixel_and_their_mean_its_value() {
        // As the encode pass places them, with a span of one.
        for x in 0..16384_u32 {
            let centre = (x as f32 + 0.5) * 1.0;
            assert_eq!([-0.25, 0.25].map(|o| (centre + o).floor() as u32), [x, x]);
        }
        // As it sums them. The exponent changes nothing.
        for bits in (0x3f00_0000..0x3f80_0000_u32).step_by(7) {
            let v = f32::from_bits(bits);
            assert_eq!((0.0 + v + v + v + v) * 0.25, v);
        }
    }

    #[test]
    fn guide_regions_stay_inside_their_textures() {
        assert_eq!(guide_region([1280, 720], [2560, 1440]), [1280, 720]);
        assert_eq!(
            guide_region([0, 0], [2560, 1440]),
            [2560, 1440],
            "a frame that did not say uses the whole"
        );
        assert_eq!(guide_region([4000, 720], [2560, 1440]), [2560, 720]);
    }

    #[test]
    fn a_motion_vector_scale_of_none_is_one() {
        assert_eq!(scale_or_one(0.0), 1.0);
        assert_eq!(scale_or_one(-0.5), -0.5);
        assert_eq!(scale_or_one(1920.0), 1920.0);
    }

    #[test]
    fn disabled_by_default_and_reset_does_not_request_guides() {
        assert!(!asked());
        assert_eq!(scale(), USUAL_SCALE);
        assert_eq!(epoch(), 0);
        ask(Some(true));
        assert!(asked());
        assert_eq!(epoch(), 0, "no probe has passed");
        EPOCH.store(PENDING + 1, Relaxed);
        ACTIVE_SCALE.store(0.75_f32.to_bits(), Relaxed);
        suspend();
        assert!(asked(), "disabling the upscaler preserves the preference");
        assert_eq!(epoch(), 0, "stale guides cannot be reused");
        assert_eq!(ACTIVE_SCALE.load(Relaxed), 0);
        ask(None);
        assert!(!asked());
        assert_eq!(epoch(), 0);
    }

    #[test]
    fn force_on_skips_memory_backoff_and_clears_pauses() {
        assert!(!force_env_truthy(None));
        assert!(["", "0", "off", "false", "no", "auto"].into_iter().all(|v| !force_env_truthy(Some(v))));
        assert!(["1", " ON ", "true", "Yes"].into_iter().all(|v| force_env_truthy(Some(v))));
        assert!(!forced_by_environment(), "test expects LARP_NR_FORCE unset");

        let size = [2560, 1440];
        let budget = 12 << 30;
        let over = figures(budget, budget + SEVERE_OVER + 1);
        let mut p = presenter();
        assert!(p.should_block_memory(false, true, true, 0, 4, over, size, size));
        assert!(p.recovery.is_some());
        assert!(!p.should_block_memory(true, true, true, 1, 4, over, size, size));
        assert!(p.recovery.is_none());
        assert_eq!(p.relapses, 0);
        assert_eq!((p.card_strain.frames, p.level_strain.frames), (0, 0));

        pause(MEMORY);
        ask_force(true);
        assert!(forced() && force_asked());
        assert_eq!(PAUSE.load(Relaxed), 0);
        pause(DIRECT);
        ask_force(false);
        assert!(!forced());
        ask_force(true);
        assert_eq!(PAUSE.load(Relaxed), 0);
        ask_force(false);
    }
}
