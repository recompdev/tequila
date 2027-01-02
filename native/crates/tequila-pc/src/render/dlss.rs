//! NVIDIA's DLSS in the place of the engine's upscaler, and the engine's calls to it, which go on to AMD's FSR if that is to do it ([`super::fsr`]).
//!
//! The engine can hand its picture to an upscaler that is not its own ([`super::upscaler`]: which, and how large the engine draws for it). It then
//! calls four functions of a library of AMD's (their descriptions are public: `ffx_api.h`, `ffx_upscale.h`). Those four are here and are answered by
//! DLSS, which is recorded in a list of ours where the engine's call stands ([`Recorder::aside`]). The library with NVIDIA's part of it comes with the
//! driver and is called through its exports (`nvsdk_ngx.h`); nothing of it is in this program. From Darner's `dlss.rs` (GPL-3.0-or-later).
use std::collections::HashMap;
use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT};
use windows::core::Interface;

use super::dlss_inputs::{self, Masks, Numbers, done_with, room, says};
use super::{anr, dlss_resets, fsr, xess};
use super::overlap;
use super::passes::{Batch, Is, turn_batch, turn_pair};
use super::recorder::Recorder;
use super::raw;
use super::raw_seen;
use super::raw_shadows;
use super::rr;
use super::sharpen;
use super::vipt;
use super::upscaler::{self, Who};

pub(super) type Params = c_void;
type Init = unsafe extern "C" fn(*const u8, i32, *const u8, *const u16, *mut c_void, u32, *const Info) -> u32;
pub(super) type GetParams = unsafe extern "C" fn(*mut *mut Params) -> u32;
type Destroy = unsafe extern "C" fn(*mut Params) -> u32;
type Create = unsafe extern "C" fn(*mut c_void, i32, *mut Params, *mut *mut c_void) -> u32;
type Evaluate = unsafe extern "C" fn(*mut c_void, *const c_void, *const Params, *const c_void) -> u32;
type Release = unsafe extern "C" fn(*mut c_void) -> u32;

/// `NVSDK_NGX_FeatureCommonInfo`.
#[repr(C)]
struct Info {
    paths: *const *const u16,
    count: u32,
    internal: *mut c_void,
    log: usize,
    level: u32,
    alone: bool,
}

/// Places in the table of `NVSDK_NGX_Parameter`: the compiler puts functions of one name in the reverse order.
pub(super) mod slot {
    pub(in super::super) const SET_POINTER: usize = 0;
    pub(super) const SET_RESOURCE: usize = 1;
    pub(super) const SET_I32: usize = 3;
    pub(super) const SET_U32: usize = 4;
    pub(super) const SET_F32: usize = 6;
    pub(in super::super) const GET_I32: usize = 11;
    pub(in super::super) const GET_U32: usize = 12;
}

#[derive(Clone, Copy)]
pub(super) struct Map(pub(super) *mut Params);

impl Map {
    fn at(self, slot: usize) -> usize {
        // SAFETY: a live object of the library's, its table first; the table has 17 places.
        unsafe { (*(self.0 as *const *const usize)).add(slot).read() }
    }

    pub(super) fn u32(self, name: &CStr, value: u32) {
        // SAFETY: the table's function for this kind of value, by the library's header; a text with an end.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, u32)>(self.at(slot::SET_U32))(self.0, name.as_ptr(), value) }
    }

    pub(super) fn i32(self, name: &CStr, value: i32) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, i32)>(self.at(slot::SET_I32))(self.0, name.as_ptr(), value) }
    }

    pub(super) fn f32(self, name: &CStr, value: f32) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, f32)>(self.at(slot::SET_F32))(self.0, name.as_ptr(), value) }
    }

    pub(super) fn resource(self, name: &CStr, value: *mut c_void) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, *mut c_void)>(self.at(slot::SET_RESOURCE))(self.0, name.as_ptr(), value) }
    }

    /// The library reads what is there when it is called next.
    pub(super) fn pointer(self, name: &CStr, value: *const c_void) {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*mut Params, *const i8, *const c_void)>(self.at(slot::SET_POINTER))(self.0, name.as_ptr(), value) }
    }

    pub(super) fn get(self, slot: usize, name: &CStr) -> Option<u32> {
        let mut out = 0u64;
        // SAFETY: as above; no kind of value has more than eight bytes.
        let said = unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(*const Params, *const i8, *mut u64) -> u32>(self.at(slot))(self.0, name.as_ptr(), &mut out) };
        well(said).then_some(out as u32)
    }
}

/// Failures are 0xBAD0_0000 and on.
pub(super) fn well(said: u32) -> bool {
    said & 0xFFF0_0000 != 0xBAD0_0000
}

#[derive(Clone, Copy)]
pub(super) struct Ngx {
    pub(super) allocate: GetParams,
    pub(super) destroy: Destroy,
    pub(super) create: Create,
    pub(super) evaluate: Evaluate,
    pub(super) release: Release,
}

pub(super) static NGX: OnceLock<Ngx> = OnceLock::new();

// Only the frame evaluation slot is mutable by clients. Lifecycle, prewarm
// and neural rendering keep their original driver calls.
type FrameTable = [AtomicUsize; 6];
const FRAME_EVAL: usize = 4;
static FRAME_TABLE: OnceLock<Option<&'static FrameTable>> = OnceLock::new();

fn publish_api(table: &FrameTable, addresses: [usize; 6]) -> bool {
    if addresses.contains(&0) || table.iter().any(|entry| entry.load(Acquire) != 0) {
        return false;
    }
    // A client may already be polling. Publish EvaluateFeature last.
    for i in [0, 1, 2, 3, 5, FRAME_EVAL] {
        table[i].store(addresses[i], Release);
    }
    true
}

fn publish_frame_api(ngx: &Ngx, able: GetParams) -> Option<&'static FrameTable> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    if larp_modman::env_off() || !crate::mods::compat_enabled() {
        return None;
    }
    // SAFETY: this program is mapped for the process lifetime. Its data export
    // is six aligned, initially zero words in .pcdata. Older programs lack it.
    let table = unsafe {
        let exe = GetModuleHandleW(std::ptr::null());
        if exe.is_null() {
            return None;
        }
        let at = GetProcAddress(exe, c"TequilaNativeNgxD3D12".as_ptr().cast())? as *const FrameTable;
        if !at.is_aligned() {
            return None;
        }
        &*at
    };
    let addresses = [
        able as usize, ngx.allocate as usize, ngx.destroy as usize,
        ngx.create as usize, ngx.evaluate as usize, ngx.release as usize,
    ];
    if !publish_api(table, addresses) {
        return None;
    }
    tracing::info!("DLSS: Native host frame API ready (6 NGX entries)");
    Some(table)
}

fn frame_evaluator(table: &FrameTable, original: Evaluate) -> Evaluate {
    let addr = table[FRAME_EVAL].load(Acquire);
    if addr == 0 || addr == original as usize {
        return original;
    }
    // SAFETY: as for other in-process native plugin callbacks, a client must
    // publish a live function with the NGX ABI and restore it before unloading.
    unsafe { std::mem::transmute::<usize, Evaluate>(addr) }
}

fn frame_call(ngx: &Ngx) -> Evaluate {
    let Some(Some(table)) = FRAME_TABLE.get() else { return ngx.evaluate };
    frame_evaluator(table, ngx.evaluate)
}

// Loading screens present frames before the first upscaler evaluation.
// Clients can inspect the title during that interval, once per process.
// Check on the serialized presentation path even for non-upscaled frames.
pub(super) fn sync_frame_client() {
    let Some(ngx) = NGX.get() else { return };
    let Some(Some(table)) = FRAME_TABLE.get() else { return };
    let call = frame_evaluator(table, ngx.evaluate);
    let attached = call as usize != ngx.evaluate as usize;
    static ATTACHED: AtomicBool = AtomicBool::new(false);
    if ATTACHED.load(Acquire) != attached {
        crate::mods::frame_client_changed(attached);
        ATTACHED.store(attached, Release);
        tracing::info!(attached, "DLSS: Native frame client changed");
    }
}

/// The library is for one thread at a time.
pub(super) static ONE: Mutex<()> = Mutex::new(());

/// Whether DLSS is to be had.
pub(super) fn there() -> bool {
    NGX.get().is_some()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Where the driver says its part is.
fn cores() -> Vec<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let keys = [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ];
    let read = |(key, value): (&str, &str)| {
        let (key, value, mut text, mut bytes) = (wide(key), wide(value), vec![0u16; 1024], 2048u32);
        // SAFETY: texts with an end, and room for so many bytes.
        let said = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut bytes) };
        let end = text.iter().position(|&c| c == 0)?;
        (said == 0).then(|| format!(r"{}\_nvngx.dll", String::from_utf16_lossy(&text[..end]).trim_end_matches('\\')))
    };
    keys.into_iter().filter_map(read).collect()
}

/// Gets the driver's part ready. `models`: folders with `nvngx_dlss.dll`. An error says why DLSS is not to be had.
pub(super) fn prepare(device: &ID3D12Device, models: &[std::path::PathBuf]) -> Result<String, String> {
    use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    // SAFETY: texts with an end; the driver's own library.
    let found = cores().into_iter().find_map(|path| {
        let library = unsafe { LoadLibraryExW(wide(&path).as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        (!library.is_null()).then_some((library, path))
    });
    let (library, path) = found.ok_or("the driver has no part for it")?;
    let lookup = super::streamline::lookup();
    let export = |name: &CStr| {
        // SAFETY: a library that stays, a text with an end.
        unsafe { lookup(library, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("the driver's part has no {}", name.to_string_lossy()))
    };
    // SAFETY: the exports by their header.
    let (init, able, ngx) = unsafe {
        (
            std::mem::transmute::<usize, Init>(export(c"NVSDK_NGX_D3D12_Init_ProjectID")?),
            std::mem::transmute::<usize, GetParams>(export(c"NVSDK_NGX_D3D12_GetCapabilityParameters")?),
            Ngx {
                allocate: std::mem::transmute::<usize, GetParams>(export(c"NVSDK_NGX_D3D12_AllocateParameters")?),
                destroy: std::mem::transmute::<usize, Destroy>(export(c"NVSDK_NGX_D3D12_DestroyParameters")?),
                create: std::mem::transmute::<usize, Create>(export(c"NVSDK_NGX_D3D12_CreateFeature")?),
                evaluate: std::mem::transmute::<usize, Evaluate>(export(c"NVSDK_NGX_D3D12_EvaluateFeature")?),
                release: std::mem::transmute::<usize, Release>(export(c"NVSDK_NGX_D3D12_ReleaseFeature")?),
            },
        )
    };
    // (It may look into these at any time.)
    let folders: Vec<*const u16> = models.iter().map(|m| wide(&m.to_string_lossy()).leak().as_ptr()).collect();
    let folders = folders.leak();
    let info = Box::leak(Box::new(Info { paths: folders.as_ptr(), count: folders.len() as u32, internal: std::ptr::null_mut(), log: 0, level: 0, alone: false }));
    let data = wide(&std::env::temp_dir().to_string_lossy());
    // SAFETY: texts with an end, a live device, and what stays for good.
    let said = unsafe { init(c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10".as_ptr().cast(), 0, c"1.0".as_ptr().cast(), data.as_ptr(), device.as_raw(), 0x15, info) };
    if !well(said) {
        return Err(format!("it does not begin ({said:#x})"));
    }
    let mut can = std::ptr::null_mut();
    // SAFETY: a place for the answer.
    let said = unsafe { able(&mut can) };
    if !well(said) || can.is_null() {
        return Err(format!("it does not say what it can do ({said:#x})"));
    }
    let map = Map(can);
    // (Whether its table is the one we think it is.)
    map.u32(c"tequila.try", 0x1234_5678);
    if map.get(slot::GET_U32, c"tequila.try") != Some(0x1234_5678) {
        return Err("its parameters are laid out in a way we do not know".into());
    }
    super::neural::core_is(&ngx, able);
    let there = map.get(slot::GET_I32, c"SuperSampling.Available");
    let why = map.get(slot::GET_I32, c"SuperSampling.FeatureInitResult");
    let rays = [c"SuperSamplingDenoising.Available", c"SuperSamplingDenoising.NeedsUpdatedDriver", c"SuperSamplingDenoising.FeatureInitResult"].map(|n| map.get(slot::GET_I32, n));
    let generates = super::streamline::offers(super::dlssg::able(map)).map(|most| (super::unlock::most(most), most));
    // SAFETY: what it made for us.
    unsafe { (ngx.destroy)(can) };
    if there != Some(1) {
        return Err(format!("this card or driver has none ({why:x?})"));
    }
    rr::offered(rays[0] == Some(1), &format!("another driver wanted: {:?}, the library's answer: {:x?}", rays[1], rays[2]));
    let _ = NGX.set(ngx);
    FRAME_TABLE.get_or_init(|| publish_frame_api(&ngx, able));
    super::generate::offered(generates);
    log_state("init");
    Ok(path)
}

/// Gets DLSS ready if it is to be had.
pub(super) fn install(device: &ID3D12Device) {
    let models = super::nvidia_files::folders();
    match prepare(device, &models) {
        Ok(path) => tracing::info!("DLSS: ready ({path}; models: {models:?})"),
        Err(why) => tracing::warn!("DLSS: not to be had: {why}"),
    }
}

/// Our function for one of the library's names.
pub(crate) fn function(name: &str) -> Option<usize> {
    let ours = match name {
        "ffxCreateContext" => create as *const () as usize,
        "ffxDestroyContext" => destroy as *const () as usize,
        "ffxQuery" => query as *const () as usize,
        "ffxDispatch" => dispatch as *const () as usize,
        _ => return None,
    };
    upscaler::any().then_some(ours)
}

const DONE: u32 = 0;
const FAILED: u32 = 1;
const UNKNOWN: u32 = 2;
const WRONG: u32 = 6;

// How the engine describes its upscaler.
const HDR: u32 = 1;
const VECTORS_AT_OUTPUT: u32 = 1 << 1;
const VECTORS_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const AUTO_EXPOSURE: u32 = 1 << 5;

struct Feature {
    handle: usize,
    params: usize,
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
    model: Option<u32>,
    /// The preset actually accepted, including any fallback.
    accepted: u32,
    /// A preset letter alone does not distinguish RR from SR.
    rays: bool,
    /// What the library was told for a part of the output's size ([`quality`]).
    quality: i32,
}

/// Those of others, which do it in DLSS's place.
enum Other {
    Fsr(fsr::Context),
    Xess(xess::Context),
    Anr(anr::Context),
}

impl Other {
    fn is_anr(&self) -> bool {
        matches!(self, Other::Anr(_))
    }
}

/// Features made before a picture asks for them ([`make_ahead`]): Ray Reconstruction's, and DLSS's own.
#[derive(Default)]
struct Ahead {
    rays: Option<Feature>,
    feature: Option<Feature>,
}

impl Drop for Ahead {
    fn drop(&mut self) {
        leave(self.rays.take());
        leave(self.feature.take());
    }
}

type SrKey = ([u32; 2], [u32; 2], Option<u32>);

struct SrReturn {
    key: SrKey,
    result: Result<Ahead, String>,
}

#[derive(Default)]
struct Asked {
    flags: u32,
    most: [u32; 2],
    feature: Option<Feature>,
    /// The one that takes the noise out of rays too ([`super::rr`]), and how many pictures in a row it made.
    rays: Option<Feature>,
    steady: u32,
    /// So many pictures in a row went without what Ray Reconstruction wants to know, and without the wish for it.
    missed: u32,
    unwanted: u32,
    /// Completed draws at the previous evaluation, to distinguish a light menu
    /// from a world that has persistently lost its guides.
    drawn: u64,
    ahead: Arc<Mutex<Ahead>>,
    /// Async SR creation/recreation via `feature_alone` (dedicated queue + fence).
    returning: Option<(SrKey, Receiver<SrReturn>)>,
    /// AMD's or Intel's, if that is who does it.
    other: Option<Other>,
    refused: Option<SrKey>,
    sr_retries: u8,
    /// The last picture of Ray Reconstruction's.
    rebuilt: Option<Rebuilt>,
    /// Which made the picture before this one (that with the rays: `true`); none: there is nothing before the next.
    last: Option<bool>,
    /// The light of that picture was VIPT's ([`vipt::guides`]).
    of_paths: bool,
    /// Only a successful, consecutive RR evaluation can supply reflection history.
    reflection: Option<(u64, [u32; 2], rr::View)>,
    /// A film may present many frames without dispatching the upscaler at all.
    last_frame: Option<u64>,
    /// Memory for what a picture uses, and what of the engine's own it reads beside the next frame. Empty between pictures.
    used: Vec<Arc<super::textures::Tex>>,
    reads: Vec<u32>,
}

/// Where a picture of Ray Reconstruction's is, and how many the window had been given by then.
#[derive(Clone, Copy)]
struct Rebuilt {
    texture: u32,
    shown: u64,
}

impl Rebuilt {
    /// `LARP_RR_HOLD_FRAMES`: when Ray Reconstruction's surfaces are missing for a moment, its last picture stays, for so many pictures (`missed`: which
    /// one it is) and no more than two that are shown: a loading screen can show hundreds without one that is made large. (From Tequila's `dlss.rs`,
    /// GPL-3.0-or-later.)
    fn stays(self, most: u32, missed: u32, texture: u32, shown: u64) -> bool {
        (1..=most).contains(&missed) && texture == self.texture && shown.checked_sub(self.shown).is_some_and(|gap| gap <= 2)
    }

    fn most() -> u32 {
        static SAID: OnceLock<u32> = OnceLock::new();
        // Smart returns draw the current frame even when there is no warm SR.
        *SAID.get_or_init(|| std::env::var("LARP_RR_HOLD_FRAMES").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(if smart_sr() { 0 } else { 8 }).min(60))
    }
}

static CONTEXTS: Mutex<Option<HashMap<usize, Asked>>> = Mutex::new(None);
/// Count the actual backend, including a failed FSR/XeSS creation falling back to DLSS.
static DLSS_CONTEXTS: AtomicUsize = AtomicUsize::new(0);
/// Those that another library serves, and how many of them ANR's.
static OTHER_CONTEXTS: AtomicUsize = AtomicUsize::new(0);
static ANR_CONTEXTS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn has_dlss() -> bool {
    there() && DLSS_CONTEXTS.load(Acquire) != 0
}

/// Whether the engine has one that can take the noise out of rays: DLSS or ANR.
pub(super) fn may_reconstruct() -> bool {
    has_dlss() || ANR_CONTEXTS.load(Acquire) != 0
}

/// LARP_PC_DLSS_PIPE_OPT=0 restores separate raw distance, XeSS barriers and neural recording.
pub(super) fn pipe_opt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_DLSS_PIPE_OPT"))
}

/// Whether a question of the engine's ([`query`]) has to look at its context. Only another's context has an answer of its own. The engine asks for
/// the next picture's place within a pixel while the picture before it may still be recorded, which holds [`CONTEXTS`] for all of NVIDIA's call.
/// `LARP_PC_DLSS_CPU_FAST=0`: every question waits for that, as before.
fn asks_context() -> bool {
    static FAST: OnceLock<bool> = OnceLock::new();
    OTHER_CONTEXTS.load(Acquire) != 0 || !*FAST.get_or_init(|| says("LARP_PC_DLSS_CPU_FAST"))
}

/// Features nobody records with any more, which lists on their way may still use.
static LEFT: Mutex<Vec<(Instant, usize, usize)>> = Mutex::new(Vec::new());
/// The same of others' contexts.
static LEFT_OTHERS: Mutex<Vec<(Instant, Other)>> = Mutex::new(Vec::new());
static NEXT: AtomicUsize = AtomicUsize::new(1);
static MADE: AtomicU64 = AtomicU64::new(0);

pub(super) fn held<T>(lock: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

/// Minimum grace period for unused scratch resources: age alone is not proof of GPU completion.
pub(super) const GONE: Duration = Duration::from_secs(5);

// Scratch textures are referenced by raw descriptors and CopyResource, not
// owned by the command list. A long stall can outlive the cache grace period.
static LISTS: OnceLock<Arc<dyn super::recorder::Lists>> = OnceLock::new();

pub(super) fn retired(since: Instant) -> bool {
    since.elapsed() >= GONE && LISTS.get().is_none_or(|lists| lists.through(since))
}

/// `LARP_XESS_JITTER=negate`: to look for a slip of the sign.
fn xess_negates() -> bool {
    static NEGATES: OnceLock<bool> = OnceLock::new();
    *NEGATES.get_or_init(|| std::env::var("LARP_XESS_JITTER").as_deref() == Ok("negate"))
}

fn held_here<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

fn leave(feature: Option<Feature>) {
    if let Some(f) = feature {
        held(&LEFT).push((Instant::now(), f.handle, f.params));
    }
}

/// Run even if the next picture is FSR or plain. Never wait for NGX creation here.
/// The context lock excludes new recordings with a feature once leave takes it.
pub(super) fn sweep(through: impl Fn(Instant) -> bool) {
    sweep_with(&LEFT_OTHERS, NGX.get(), &through);
    sweep_anr(through);
}

/// (While a context of ANR's is there its own pictures do it, on the thread that uses the library.)
fn sweep_anr(through: impl Fn(Instant) -> bool) {
    if ANR_CONTEXTS.load(Acquire) == 0 {
        anr::sweep(through);
    }
}

fn sweep_with<T>(others: &Mutex<Vec<(Instant, T)>>, ngx: Option<&Ngx>, through: impl Fn(Instant) -> bool) {
    // The other contexts do not need NGX, and their destruction may call back into the renderer.
    let done: Vec<_> = {
        let mut retired = held_here(others);
        retired.extract_if(.., |(since, _)| through(*since)).collect()
    };
    drop(done);

    let Some(ngx) = ngx else { return };
    // A loading screen can stop dispatching altogether. Retire an idle fallback
    // even then, without waiting for the recorder or touching an active SR.
    if super::card::short() && dlss_inputs::vram_trim() && smart_sr() && keep_override() != Some(true)
        && let Ok(mut contexts) = CONTEXTS.try_lock()
        && let Some(all) = contexts.as_mut()
    {
        for asked in all.values_mut() {
            if asked.idle_sr() {
                leave(asked.feature.take());
            }
        }
    }
    sweep_features(ngx, through);
}

fn sweep_features(ngx: &Ngx, through: impl Fn(Instant) -> bool) {
    release_ready(&LEFT, &ONE, through, |handle, params| {
        // SAFETY: made by the library for us, with all referencing lists complete.
        unsafe {
            (ngx.release)(handle as *mut c_void);
            (ngx.destroy)(params as *mut Params);
        }
    });
}

fn release_ready(left: &Mutex<Vec<(Instant, usize, usize)>>, one: &Mutex<()>, through: impl Fn(Instant) -> bool, mut release: impl FnMut(usize, usize)) {
    if held_here(left).is_empty() {
        return;
    }
    let Ok(_one) = one.try_lock() else { return };
    let done: Vec<_> = held_here(left).extract_if(.., |(since, ..)| through(*since)).collect();
    for (_, handle, params) in done {
        release(handle, params);
    }
}

/// The engine rebuilds the targets and starts the next feature in the same frame.
/// Try at teardown, then again before creation: making room for targets in between
/// can finish the last lists. Leave busy features to the normal frame-end sweep.
fn sweep_on_reset() {
    let Some(renderer) = super::hooks::pt_renderer() else { return };
    sweep_on_reset_with(&renderer.device, |when| renderer.lists.through(when));
}

fn sweep_on_reset_with(device: &ID3D12Device, through: impl Fn(Instant) -> bool) {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| says("LARP_PC_DLSS_RESET_RETIRE")) {
        return;
    }
    // As in rr::poll, removal can signal all fences without completing work.
    // SAFETY: a plain query of the installed device.
    let through = |when| through(when) && unsafe { device.GetDeviceRemovedReason() }.is_ok();
    sweep_anr(through);
    let Some(ngx) = NGX.get() else { return };
    sweep_features(ngx, through);
}

/// # Safety
/// `desc` is one of the engine's descriptions, which has a `T` there.
unsafe fn field<T: Copy>(desc: *const u8, at: usize) -> T {
    // SAFETY: by contract.
    unsafe { desc.add(at).cast::<T>().read_unaligned() }
}

extern "system" fn create(context: *mut usize, desc: *const u8, _memory: usize) -> u32 {
    if context.is_null() || desc.is_null() {
        return WRONG;
    }
    // SAFETY: a description of the engine's, by its kind, and its place for the answer.
    unsafe {
        if field::<u64>(desc, 0) != 0x1_0000 {
            return UNKNOWN;
        }
        sweep_on_reset();
        let mut asked = Asked { flags: field(desc, 0x10), most: [field(desc, 0x14), field(desc, 0x18)], ..Asked::default() };
        // (The engine begins anew with every reset, which is when another upscaler counts.)
        crate::settings::trial_begin(crate::settings::trials::Group::Upscaler);
        let who = upscaler::who();
        let output = [field(desc, 0x1C), field(desc, 0x20)];
        anr::describes(asked.flags, asked.most, output);
        if matches!(who, Who::Fsr | Who::Xess | Who::Anr) {
            let device = super::card::get().map(|card| card.device.clone()).ok_or("there is no card".to_owned());
            let made = device.and_then(|device| match who {
                Who::Fsr => fsr::Context::new(&device, desc, upscaler::fsr_3_1()).map(Other::Fsr),
                Who::Anr => anr::Context::new(asked.flags, asked.most, output).map(Other::Anr),
                _ => xess::Context::new(&device, asked.flags, asked.most, [field(desc, 0x1C), field(desc, 0x20)]).map(Other::Xess),
            });
            match made {
                Ok(context) => asked.other = Some(context),
                Err(why) => tracing::warn!("{}: not made: {why}{}", match who { Who::Fsr => "FSR", Who::Anr => "ANR", _ => "XeSS" }, if there() { "; DLSS does it" } else { "" }),
            }
        }
        tracing::info!("upscaler: the engine begins with it: at most {:?}, to {:?}, marks {:#x}", asked.most, [field::<u32>(desc, 0x1C), field::<u32>(desc, 0x20)], asked.flags);
        if asked.other.is_none() {
            DLSS_CONTEXTS.fetch_add(1, Release);
            if there() {
                // (Also where FSR or XeSS was chosen and could not be made.)
                upscaler::dlss_stands_in();
                make_ahead(&asked, [field(desc, 0x1C), field(desc, 0x20)]);
            }
        } else {
            OTHER_CONTEXTS.fetch_add(1, Release);
            ANR_CONTEXTS.fetch_add(asked.other.as_ref().is_some_and(Other::is_anr).into(), Release);
        }
        let name = NEXT.fetch_add(1, Relaxed);
        held(&CONTEXTS).get_or_insert_default().insert(name, asked);
        context.write(name);
    }
    DONE
}

extern "system" fn destroy(context: *mut usize, _memory: usize) -> u32 {
    if context.is_null() {
        return WRONG;
    }
    // SAFETY: the engine's place for what `create` gave it.
    let name = unsafe { context.replace(0) };
    match held(&CONTEXTS).get_or_insert_default().remove(&name) {
        Some(asked) => {
            if asked.other.is_none() {
                DLSS_CONTEXTS.fetch_sub(1, Release);
            } else {
                OTHER_CONTEXTS.fetch_sub(1, Release);
                ANR_CONTEXTS.fetch_sub(asked.other.as_ref().is_some_and(Other::is_anr).into(), Release);
            }
            leave(asked.feature);
            leave(asked.rays);
            let mut other = asked.other;
            if let Some(Other::Anr(context)) = &mut other {
                context.ends();
            }
            held(&LEFT_OTHERS).extend(other.map(|context| (Instant::now(), context)));
        }
        None => return WRONG,
    }
    // The context lock is gone and any unclaimed prewarmed handles have been queued.
    sweep_on_reset();
    DONE
}

/// The Halton sequence, by which the picture is moved by parts of a pixel.
fn halton(mut index: i32, base: i32) -> f32 {
    let (mut part, mut sum) = (1.0f32, 0.0f32);
    while index > 0 {
        part /= base as f32;
        sum += part * (index % base) as f32;
        index /= base;
    }
    sum
}

/// Ray Reconstruction gathers its picture over at least so many of them, also where few pixels or none are left out (Darner #1229).
const RAYS_PHASES: i32 = 32;

/// How many such places there are for a width drawn and a width shown; `rays`: Ray Reconstruction makes the picture.
fn phases(render: u32, output: u32, rays: bool) -> i32 {
    let places = (8 * u128::from(output).pow(2)).div_ceil(u128::from(render.max(1)).pow(2)).min(i32::MAX as u128) as i32;
    if rays { places.max(RAYS_PHASES) } else { places }
}

extern "system" fn query(context: *mut usize, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return WRONG;
    }
    let context = if asks_context() { context } else { std::ptr::null_mut() };
    let desc = desc.cast_const();
    // (Whether another than DLSS makes the pictures of what is asked about. ANR has Ray Reconstruction, and wants the same of the engine as DLSS.)
    let mut other = false;
    if !context.is_null() {
        // SAFETY: the engine's place for what `create` gave it.
        let name = unsafe { context.read() };
        let mut all = held(&CONTEXTS);
        other = all.as_ref().and_then(|all| all.get(&name)).is_some_and(|asked| asked.other.as_ref().is_some_and(|other| !other.is_anr()));
        // SAFETY: a description of the engine's.
        let said = all.as_mut().and_then(|all| unsafe { match all.get_mut(&name)?.other.as_mut()? { Other::Fsr(context) => context.query(desc), Other::Xess(_) | Other::Anr(_) => None } });
        if let Some(DONE) = said {
            return DONE;
        }
    }
    // SAFETY: a description of the engine's, by its kind, with places for the answers.
    unsafe {
        match field::<u64>(desc, 0) {
            0x1_0004 => {
                let out = field::<*mut i32>(desc, 0x18);
                if out.is_null() {
                    return WRONG;
                }
                out.write(phases(field(desc, 0x10), field(desc, 0x14), !other && rr::on()));
            }
            0x1_0005 => {
                let (index, count) = (field::<i32>(desc, 0x10), field::<i32>(desc, 0x14));
                let (x, y) = (field::<*mut f32>(desc, 0x18), field::<*mut f32>(desc, 0x20));
                if count <= 0 || x.is_null() || y.is_null() {
                    return WRONG;
                }
                let index = index.rem_euclid(count) + 1;
                x.write(halton(index, 2) - 0.5);
                y.write(halton(index, 3) - 0.5);
            }
            0x1_0008 => {
                let out = field::<*mut [u64; 2]>(desc, 0x10);
                if out.is_null() {
                    return WRONG;
                }
                out.write_unaligned([0; 2]);
            }
            _ => return UNKNOWN,
        }
    }
    DONE
}

/// What the library calls a picture drawn so large for such an output. DLSS's own smoothing of edges is only for one drawn as large as it is shown.
/// (It has a number for Ultra Quality, 4, but refuses to make a feature by it; with that of Quality it takes every size.)
fn quality(render: [u32; 2], output: [u32; 2]) -> i32 {
    match render[0] as f32 / output[0].max(1) as f32 {
        _ if render == output => 5,
        p if p >= 0.65 => 2,
        p if p >= 0.57 => 1,
        p if p >= 0.49 => 0,
        _ => 3,
    }
}

const PRESET_K: u32 = 11;
const PRESET_M: u32 = 13;
/// Ray Reconstruction's two of now.
const RAYS_D: u32 = 4;
const RAYS_E: u32 = 5;
const RAYS_F: u32 = 6;
/// The whole u32 range is a valid explicit request. Keep Auto outside it.
static MODEL: AtomicU64 = AtomicU64::new(u64::MAX);

fn asked_model() -> Option<u32> {
    MODEL.load(Relaxed).try_into().ok()
}

static LAST_MODEL: AtomicU32 = AtomicU32::new(0);
static LAST_WAS_RAYS: AtomicBool = AtomicBool::new(false);

/// The preset of the last successful evaluation, SR or Ray Reconstruction.
pub(super) fn model_letter() -> Option<String> {
    let model = LAST_MODEL.load(Relaxed);
    (1..=26).contains(&model).then(|| char::from(b'A' + model as u8 - 1).to_string())
}

/// Which feature last made a picture, independent of requests and prewarming.
pub(super) fn last_was_rays() -> bool {
    LAST_WAS_RAYS.load(Relaxed)
}

fn evaluation_result(said: u32, accepted: u32, rays: bool) -> Result<(), String> {
    if !well(said) {
        return Err(format!("the library refuses a picture ({said:#x})"));
    }
    let previous = (LAST_MODEL.swap(accepted, Relaxed), LAST_WAS_RAYS.swap(rays, Relaxed));
    if previous != (accepted, rays) {
        log_state("eval_switch");
    }
    Ok(())
}

pub(super) fn log_state(reason: &str) {
    let rr_backoff = rr::paused();
    let rr_on = (upscaler::may_be_dlss() || upscaler::by_anr()) && rr::enabled() && !rr::no_room_active() && !rr_backoff;
    if !rr_on {
        raw::without_rr(reason);
    }
    tracing::info!(
        target: "dlss_state",
        reason,
        rr_asked = rr::asked(),
        rr_offered = rr::is_offered(),
        rr_on,
        rr_no_room = rr::no_room_active(),
        rr_forced = rr::force_enabled(),
        rr_backoff,
        raw_armed = raw::armed(),
        raw_backoff = raw::paused(),
        firefly_bias_fix = rr::firefly_fix(),
        sr_asked_preset = %asked_model().map_or_else(|| "auto".to_owned(), letter),
        rr_asked_preset = %match rr::model() { 0 => "auto".to_owned(), model => letter(model) },
        active_preset = %model_letter().unwrap_or_else(|| "none".to_owned()),
        active_rr = last_was_rays(),
        "dlss/rr state"
    );
}

/// The model the player wants, by the library's number.
pub(crate) fn ask_model(model: Option<u32>) {
    let next = model.map_or(u64::MAX, u64::from);
    if MODEL.swap(next, Relaxed) != next {
        log_state("dlss_ask_model");
    }
}

/// Whether a card of this name reckons model M without numbers of eight bits: RTX 20 and 30, and the workstation cards of their time.
fn is_older(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let has = |part: &str| name.contains(part);
    let newer = name.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "ADA") || has("L40") || has("BLACKWELL") || !has("QUADRO") && (has("RTX 40") || has("RTX 50"));
    !newer && ["RTX 30", "RTX 20", "RTX A", "QUADRO RTX", "TITAN RTX"].into_iter().any(has)
}

/// Whether a card of this name is an RTX 40 or a workstation card of that time (Ada), which makes one picture to a frame by itself. (What the driver offers
/// does not tell: where it has no number an RTX 30 says one too.) From Tequila's `crates/larp-gpu/src/framewarp/mfg.rs`.
fn is_ada(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    name.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "ADA") || name.contains("L40") || name.contains("RTX 40") && !name.contains("QUADRO")
}

/// [`is_ada`] of the card in use.
pub(super) fn on_ada() -> bool {
    static ADA: OnceLock<bool> = OnceLock::new();
    *ADA.get_or_init(|| super::figures::card_name().is_some_and(|name| is_ada(&name)))
}

/// The models to try for DLSS, in turn. Nothing chosen: M, but K on RTX 20 and 30, which M takes a quarter of their frame rate and twice the memory;
/// and K where the library is older than M (before 310.4). (After Tequila's `dlss.rs`, the choice by card after VODKA v0.9.1.)
/// (`older` is not said of one with the package that brings M for it, [`super::unlock`].)
fn models(asked: Option<u32>, older: bool) -> Vec<u32> {
    match asked {
        None if older => vec![PRESET_K],
        None => vec![PRESET_M, PRESET_K],
        Some(asked) => vec![asked],
    }
}

/// Only Auto follows the renderer and driver. Explicit presets pass through unchanged.
fn rays_model(asked: u32, pt: bool, has_f: bool) -> u32 {
    match asked {
        0 if !pt => RAYS_D,
        0 if has_f => RAYS_F,
        0 => RAYS_E,
        model => model,
    }
}

fn effective_rays_model() -> u32 {
    let asked = rr::model();
    let pt = super::vipt::on() || super::vipt::runs() || super::pt::is_active();
    rays_model(asked, pt, asked == 0 && pt && has_f())
}

/// Whether the driver has model F. (One that does not say its number is taken to.)
fn has_f() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        let version = || {
            let driver = super::driver_profile::Driver::load().ok()?;
            let (mut version, mut branch) = (0u32, [0u8; 64]);
            // SAFETY: `NvAPI_SYS_GetDriverAndBranchVersion` by its header, with room for both answers.
            let said = unsafe { driver.get::<unsafe extern "C" fn(*mut u32, *mut u8) -> i32>(0x2926_aaad).ok()?(&mut version, branch.as_mut_ptr()) };
            (said == 0 && version != 0).then_some(version)
        };
        let version = version();
        if let Some(v) = version.filter(|&v| v < 58_000) {
            tracing::warn!("Ray Reconstruction: driver {}.{:02} has no model F (580.00 has): PT Auto uses model E", v / 100, v % 100);
        }
        version.is_none_or(|v| v >= 58_000)
    })
}

/// What a feature is made for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Request {
    flags: u32,
    /// The most that is drawn for it.
    render: [u32; 2],
    output: [u32; 2],
    quality: i32,
    auto_exposure: bool,
}

impl Request {
    /// For a picture drawn in `render`; `most`: what the engine said it would draw at most.
    fn of(flags: u32, most: [u32; 2], render: [u32; 2], output: [u32; 2], auto_exposure: bool) -> Request {
        let quality = quality(render, output);
        let room = [0, 1].map(|i| most[i].min(output[i]).max(render[i]));
        Request { flags, render: if quality == 5 { render } else { room }, output, quality, auto_exposure }
    }
}

/// Makes a feature with the first of its models that the library takes. The library is ours, and `list` is open.
fn feature(ngx: &Ngx, list: *mut c_void, request: Request, rays: bool) -> Result<Feature, String> {
    if rays {
        let model = effective_rays_model();
        return feature_with(ngx, list, request, true, Some(model), model, [model; 6]);
    }
    let asked = asked_model();
    let older = super::figures::card_name().is_some_and(|name| is_older(&name)) && !super::unlock::int8_wanted();
    let mut said = Err("no model".to_owned());
    for model in models(asked, older) {
        said = feature_with(ngx, list, request, false, asked, model, [model; 6]);
        match &said {
            Ok(_) => break,
            Err(why) => tracing::warn!("DLSS: model {}: {why}", letter(model)),
        }
    }
    said
}

/// The marks a feature is made with. Ray Reconstruction is never left to find the exposure itself (Darner #1229).
fn creation_flags(flags: u32, auto_exposure: bool, rays: bool) -> i32 {
    let marks = [(flags & HDR != 0, 1), (flags & VECTORS_AT_OUTPUT == 0, 2), (flags & VECTORS_JITTERED != 0, 4), (flags & DEPTH_INVERTED != 0, 8), (auto_exposure && !rays, 64)];
    marks.iter().map(|&(on, bit)| if on { bit } else { 0 }).sum()
}

/// Whether a feature serves a picture as to its exposure. One that finds it itself takes every picture; Ray Reconstruction never does, and takes them
/// too: with the engine's where there is one.
fn exposure_fits(made_auto: bool, rays: bool, wanted_auto: bool) -> bool {
    rays || made_auto || !wanted_auto
}

/// What the exposure Super Resolution finds itself is multiplied with. What it finds is too bright for this game: thin leaves before the sky melt
/// together in motion, and of the lamps on a thin rope at night some flare up and others all but go out. The engine's own exposure is taken as it is.
fn exposure_scale(auto_exposure: bool, asked: Option<&str>) -> f32 {
    if !auto_exposure {
        return 1.0;
    }
    asked.and_then(|v| v.trim().parse().ok()).filter(|v: &f32| v.is_finite() && *v > 0.0).unwrap_or(0.25)
}

fn feature_with(ngx: &Ngx, list: *mut c_void, request: Request, rays: bool, asked: Option<u32>, model: u32, models: [u32; 6]) -> Result<Feature, String> {
    let Request { flags, render, output, quality, auto_exposure } = request;
    let auto_exposure = auto_exposure && !rays;
    let mut params = std::ptr::null_mut();
    // SAFETY: a place for the answer.
    let said = unsafe { (ngx.allocate)(&mut params) };
    if !well(said) || params.is_null() {
        return Err(format!("no parameters ({said:#x})"));
    }
    let map = Map(params);
    for (name, value) in [(c"CreationNodeMask", 1), (c"VisibilityNodeMask", 1), (c"Width", render[0]), (c"Height", render[1]), (c"OutWidth", output[0]), (c"OutHeight", output[1])] {
        map.u32(name, value);
    }
    map.i32(c"PerfQualityValue", quality);
    map.i32(c"DLSS.Feature.Create.Flags", creation_flags(flags, auto_exposure, rays));
    map.i32(c"DLSS.Enable.Output.Subrects", 0);
    map.i32(c"FreeMemOnReleaseFeature", 1);
    let names = if rays {
        // (One model for all of it, roughness beside the way surfaces face, depth as the engine has it.)
        map.i32(c"DLSS.Denoise.Mode", 1);
        map.u32(c"DLSS.Roughness.Mode", 1);
        map.u32(c"DLSS.Use.HW.Depth", 1);
        [
            c"RayReconstruction.Hint.Render.Preset.Performance",
            c"RayReconstruction.Hint.Render.Preset.Balanced",
            c"RayReconstruction.Hint.Render.Preset.Quality",
            c"RayReconstruction.Hint.Render.Preset.UltraPerformance",
            c"RayReconstruction.Hint.Render.Preset.UltraQuality",
            c"RayReconstruction.Hint.Render.Preset.DLAA",
        ]
    } else {
        [
            c"DLSS.Hint.Render.Preset.Performance",
            c"DLSS.Hint.Render.Preset.Balanced",
            c"DLSS.Hint.Render.Preset.Quality",
            c"DLSS.Hint.Render.Preset.UltraPerformance",
            c"DLSS.Hint.Render.Preset.UltraQuality",
            c"DLSS.Hint.Render.Preset.DLAA",
        ]
    };
    names.iter().zip(models).for_each(|(name, model)| map.u32(name, model));
    let mut handle = std::ptr::null_mut();
    // SAFETY: an open list of ours, the parameters just filled, a place for the answer.
    let said = unsafe { (ngx.create)(list, if rays { 13 } else { 1 }, params, &mut handle) };
    if !well(said) || handle.is_null() {
        // SAFETY: made just now.
        unsafe { (ngx.destroy)(params) };
        return Err(format!("{render:?} to {output:?} is refused ({said:#x})"));
    }
    tracing::info!("{}: made for {render:?} to {output:?}, mode {quality}, model {}, number {}", if rays { "Ray Reconstruction" } else { "DLSS" }, letter(model), MADE.fetch_add(1, Relaxed) + 1);
    if rays && model == RAYS_E {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!("Ray Reconstruction: try rr_preset=D if preset E leaves trails behind fast vehicles"));
    }
    Ok(Feature { handle: handle as usize, params: params as usize, render, output, auto_exposure, model: asked, accepted: model, rays, quality })
}

/// A model for people.
fn letter(model: u32) -> String {
    match model {
        0 => "the library's choice".into(),
        1..=26 => char::from(b'A' + model as u8 - 1).into(),
        _ => model.to_string(),
    }
}

// ---- Before a picture asks ------------------------------------------------------------------------------------------------------------------

/// What has to be free on the card to make a feature nobody waits for yet (it takes 0.8 GB for 3840x2160), and to have one more for the day Ray
/// Reconstruction is switched off, while the world's textures are still to come.
const ROOM: u64 = 2 << 30;
const ROOM_FOR_BOTH: u64 = 8 << 30;
/// Original budget threshold, used when smart retention is disabled.
const KEEPS_BOTH: u64 = 10 << 30;

/// By default prewarm only the requested model. A warm fallback needs 1.5 GiB
/// free on a large card, rising to 3 GiB after 600 consecutive RR pictures.
/// LARP_PC_DLSS_SMART_SR=0 restores dual prewarm, the 10 GiB policy and synchronous returns.
fn smart_sr() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_DLSS_SMART_SR"))
}

fn keep_override() -> Option<bool> {
    static SAID: OnceLock<Option<bool>> = OnceLock::new();
    *SAID.get_or_init(|| match std::env::var("LARP_DLSS_KEEP_SR").ok()?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    })
}

fn keep_sr(smart: bool, memory: Option<[u64; 2]>, short: bool, steady: u32, trim: bool) -> bool {
    // A failed budget query alone is no reason to evict an already-warm feature.
    !short && memory.filter(|&[_, room]| room != 0).map_or(smart, |[used, room]| {
        let free = room.saturating_sub(used);
        if trim && steady >= 600 && free < 3 << 30 {
            return false;
        }
        if smart { room > 12 << 30 && free >= 1536 << 20 } else { room >= KEEPS_BOTH }
    })
}

fn keeps_both(steady: u32) -> bool {
    keep_override().unwrap_or_else(|| keep_sr(smart_sr(), super::card::memory_used(), super::card::short(), steady, dlss_inputs::vram_trim()))
}

fn prewarm_sr(rays: bool, smart: bool, keep: Option<bool>, prewarm: Option<&str>) -> bool {
    !rays || (dlss_inputs::unless_off(prewarm) && (!smart || keep == Some(true) || prewarm.is_some()))
}

impl Asked {
    fn begin_picture(&mut self, frame: u64, reset: bool) -> bool {
        let gap = self.last_frame.replace(frame).is_some_and(|last| frame.abs_diff(last) > 1);
        if reset || gap {
            self.last = None;
            self.rebuilt = None;
        }
        reset || gap
    }

    fn idle_sr(&self) -> bool {
        self.feature.is_some() && self.steady >= STEADY && self.last != Some(false)
    }

    fn reconstructed(&mut self) {
        if self.last != Some(true) {
            self.steady = 0;
        }
        self.last = Some(true);
        self.steady = self.steady.saturating_add(1);
        if self.feature.is_none() {
            return;
        }
        // A brief visit to RR should not force another creation on the way back.
        let due = if smart_sr() {
            self.steady >= STEADY && super::card::short() || self.steady >= UNWANTED && self.steady.is_multiple_of(60)
        } else {
            self.steady.is_multiple_of(UNWANTED)
        };
        if due && !keeps_both(self.steady) {
            leave(self.feature.take());
        }
    }

    /// Build SR off the engine command list via `feature_alone` (dedicated queue + fence),
    /// serializing NGX with ONE without blocking the render thread. An abandoned mailbox
    /// drops `Ahead`, retiring any unclaimed handle cleanly.
    fn start_return(&mut self, device: &ID3D12Device, request: Request, key: SrKey) -> bool {
        if self.returning.as_ref().is_some_and(|(active, _)| *active == key) {
            return true;
        }
        self.returning = None;
        let (tx, rx) = mpsc::sync_channel(1);
        let device = device.clone();
        let worker = move || {
            let began = Instant::now();
            let result = match feature_alone(&device, request, false) {
                Ok(feature) => {
                    tracing::info!("DLSS: SR ready on dedicated queue in {:?}", began.elapsed());
                    Ok(Ahead { feature: Some(feature), rays: None })
                }
                Err(why) => {
                    tracing::warn!("DLSS: SR creation on dedicated queue failed: {why}");
                    Err(why)
                }
            };
            let _ = tx.send(SrReturn { key, result });
        };
        match std::thread::Builder::new().name("DLSS SR return".into()).spawn(worker) {
            Ok(_) => {
                self.returning = Some((key, rx));
                true
            }
            Err(why) => {
                tracing::warn!("DLSS: no SR return thread: {why}");
                false
            }
        }
    }

    fn poll_return(&mut self, wanted: SrKey) {
        if self.returning.as_ref().is_some_and(|(active, _)| *active != wanted) {
            self.returning = None;
            self.sr_retries = 0;
            return;
        }
        let Some((_, rx)) = &self.returning else { return };
        match rx.try_recv() {
            Ok(SrReturn { result: Ok(mut ready), .. }) if self.feature.is_none() => {
                self.feature = ready.feature.take();
                self.sr_retries = 0;
                // Force history reset on the first render with the newly created SR feature.
                self.last = None;
                // A toggle back to RR during creation starts a new retention interval.
                if dlss_inputs::vram_trim() {
                    self.steady = 0;
                }
            }
            Ok(SrReturn { key, result: Err(_) }) => {
                if self.sr_retries == 0 {
                    self.sr_retries = 1;
                } else {
                    self.refused = Some(key);
                }
                self.steady = 0;
            }
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.refused = Some(wanted);
                self.steady = 0;
            }
            Ok(_) => {}
        }
        self.returning = None;
    }
}

/// Whether the engine has begun with its upscaler.
pub(super) fn has_context() -> bool {
    held(&CONTEXTS).as_ref().is_some_and(|all| !all.is_empty())
}

/// Makes what the first picture would wait for, a fifth of a second and more, on a thread of its own: the engine begins with its upscaler long before
/// the world is there, and seconds before the next picture after a change of size. `LARP_UPSCALER_AHEAD=0` leaves it to that picture.
fn make_ahead(asked: &Asked, output: [u32; 2]) {
    let Some(card) = super::card::get().filter(|_| says("LARP_UPSCALER_AHEAD")) else { return };
    if asked.most.contains(&0) || output.contains(&0) {
        return;
    }
    let request = Request::of(asked.flags, asked.most, asked.most, output, asked.flags & AUTO_EXPOSURE != 0);
    let ahead = asked.ahead.clone();
    let hdr = asked.flags & HDR != 0;
    let work = move || {
        let began = Instant::now();
        dlss_inputs::ahead(&card.device);
        sharpen::ahead(&card.device, hdr);
        let rays = rr::on();
        if rays && let Err(why) = rr::ahead(&card.device) {
            tracing::warn!("Ray Reconstruction: its program: {why}");
        }
        let free = || super::card::memory_used().map_or(0, |[used, room]| room.saturating_sub(used));
        let mut made = held_here(&ahead);
        // (Nobody else has it any more: the engine let go of its upscaler.)
        let gone = || Arc::strong_count(&ahead) == 1;
        let keep = |done: Result<Feature, String>| done.inspect_err(|why| tracing::warn!("upscaler: not made ahead: {why}")).ok();
        if rays && !gone() && free() >= ROOM {
            made.rays = keep(feature_alone(&card.device, request, true));
        }
        let prewarm = prewarm_sr(rays, smart_sr(), keep_override(), std::env::var("LARP_RR_PREWARM_SR").ok().as_deref())
            && !(rr::enabled() && !rays && menu_open());
        if !gone() && prewarm && if rays { made.rays.is_some() && keeps_both(0) && free() >= ROOM_FOR_BOTH } else { free() >= ROOM } {
            made.feature = keep(feature_alone(&card.device, request, false));
        }
        let what = [made.rays.is_some(), made.feature.is_some()];
        tracing::info!("upscaler: made ahead in {:?}: Ray Reconstruction {}, DLSS {}", began.elapsed(), what[0], what[1]);
    };
    // (Without a thread the first picture makes them.)
    let _ = std::thread::Builder::new().name("upscaler ahead".into()).spawn(work);
}

/// A feature made with a list and a queue of its own. The card is through with that when this comes back.
fn feature_alone(device: &ID3D12Device, request: Request, rays: bool) -> Result<Feature, String> {
    let ngx = NGX.get().ok_or("DLSS is not there")?;
    on_a_list_of_ours(device, |list| {
        let _one = held(&ONE);
        feature(ngx, list.as_raw(), request, rays)
    })
}

/// Has the card run what `record` puts into a list, on a queue of its own, and waits for that.
pub(super) fn on_a_list_of_ours<T>(device: &ID3D12Device, record: impl FnOnce(&ID3D12GraphicsCommandList7) -> Result<T, String>) -> Result<T, String> {
    use crate::d3d::err;
    let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
    // SAFETY: plain creations; what the list names stays until the card has run it.
    unsafe {
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: kind, ..Default::default() }).map_err(err("a queue of ours"))?;
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).map_err(err("memory for a list of ours"))?;
        let list: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, kind, &allocator, None).map_err(err("a list of ours"))?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).map_err(err("a fence of ours"))?;
        let made = record(&list)?;
        let run = list.Close().map_err(err("a feature made ahead")).and_then(|()| {
            queue.ExecuteCommandLists(&[list.cast().ok()]);
            queue.Signal(&fence, 1).map_err(err("the end of a feature made ahead"))
        });
        if let Err(why) = run {
            // (The card may still be at it.)
            std::mem::forget((queue, allocator, list, made));
            return Err(why);
        }
        loop {
            match fence.GetCompletedValue() {
                // Device removal signals every fence. Never publish a feature from that queue.
                u64::MAX => return Err("device removed while preparing a feature".into()),
                0 => std::thread::sleep(Duration::from_millis(1)),
                _ => return Ok(made),
            }
        }
    }
}

/// `LARP_RR_BRIEF_MISS`: so many pictures in a row are only made large, evenly, when Ray Reconstruction's surfaces are missing and DLSS's own feature
/// is not there: the first after the pause menu or a cut has none yet, and the next one has. To make that feature for them held the game for a third of
/// a second. LARP_RR_MENU_PLAIN=0 disables menu detection, including when
/// the older PC-specific switch is set. A warm SR can still do the work.
fn plain_ones() -> (u32, bool) {
    static SAID: OnceLock<(u32, bool)> = OnceLock::new();
    *SAID.get_or_init(|| {
        let brief = std::env::var("LARP_RR_BRIEF_MISS").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(3).min(60);
        let menus = says("LARP_RR_MENU_PLAIN") && says("LARP_PC_RR_MENU_PLAIN");
        (brief, menus)
    })
}

fn is_menu_state(plain_menus: bool, paused: bool, photo_mode: bool, loading: bool) -> bool {
    plain_menus && ((paused && !photo_mode) || loading)
}

fn menu_open() -> bool {
    is_menu_state(plain_ones().1, tequila_input::paused(), tequila_input::photo_mode(), tequila_input::on_loading_screen())
}

// VK #4251. Even a busy map or a long load can outlive the stale-guide
// heuristic. The title's own flags also work while RR is paused for memory.
fn menu_fallback(menu: bool, warm: bool, short: bool, keep: Option<bool>) -> bool {
    menu && (!warm || short && keep != Some(true))
}

/// A menu can reset the history, change depth targets and stay open indefinitely.
/// Like cardawake, distinguish its few draws from a world with thousands.
fn plain_miss((brief, menus): (u32, bool), missed: u32, since: Option<u64>, light: bool, alone: bool, smart: bool) -> bool {
    let menu = light || since.is_some_and(|age| age <= 3600);
    menus && menu || (alone || smart) && missed <= brief
}
/// Ray Reconstruction's feature goes when nobody has wanted it for so many pictures.
const UNWANTED: u32 = 300;

// Ememas07/tequila (GPL-3.0-or-later). Wait for RR's own pressure debounce before reclaiming it.
fn release_rr(unwanted: u32, short: bool, release_on_pressure: bool) -> bool {
    unwanted >= UNWANTED || (unwanted != 0 && short && release_on_pressure)
}

/// What Ray Reconstruction wants to know of the surfaces, out of the engine's textures.
#[expect(clippy::too_many_arguments, reason = "guide inputs and the consumer motion policy")]
pub(super) fn rays_guides<'a>(
    renderer: &super::recorder::Renderer,
    batch: &Batch,
    found: &'a rr::Found,
    (color, masks, planes, inverted): (&'a Arc<super::textures::Tex>, &'a [Option<Arc<super::textures::Tex>>; 2], [f32; 2], bool),
    render: [u32; 2],
    jitter: [f32; 2],
    sanitize: Option<(&Arc<super::textures::Tex>, &mut Option<dlss_inputs::Clean>)>,
    skip_motion: bool,
) -> Result<rr::Guides<'a>, String> {
    let beside = rr::Beside { color, masks: masks.each_ref().map(Option::as_ref), planes, inverted };
    let depth = found.depth.view_format(0, false, 0).map(|f| (&found.depth.resource, DXGI_FORMAT(f as i32)));
    let raw = depth.and_then(|d| raw::has_distance((d, found.depth.id), (found.view.as_ref(), jitter), render, renderer.space.frames()));
    let guides = rr::guides_in(&renderer.device, batch, found, render, &beside, raw, sanitize, skip_motion)?;
    if let Some(depth) = depth {
        let [.., facing, far] = guides.seen();
        if super::pt::is_active() && let Some(view) = &found.view {
            // The title uses -Z forward. Convert both halves of the camera to +Z.
            let mut world = view.of_world();
            for row in &mut world { row[2] = -row[2]; }
            let mut clip = view.projection;
            clip[2] = clip[2].map(|v| -v);
            let guide = super::pt::GuidePass {
                depth_id: found.depth.id, reads: [depth, facing, far], camera: [world, clip], size: render, jitter, inverted,
            };
            // SAFETY: distance just returned these RR inputs to their home layouts.
            if let Err(why) = unsafe { super::pt::record_guide_pass(batch.list, guide) } {
                super::pt::record_refusal(why);
            }
        }
    }
    Ok(guides)
}

/// So many pictures in a row Ray Reconstruction made before it runs beside the next frame: by then it is as it stays.
const STEADY: u32 = 8;

/// What the library is told of a picture.
struct Told<'a> {
    color: &'a ID3D12Resource,
    depth: &'a ID3D12Resource,
    vectors: &'a ID3D12Resource,
    exposure: Option<&'a ID3D12Resource>,
    mask: Option<&'a ID3D12Resource>,
    out: &'a ID3D12Resource,
    render: [u32; 2],
    numbers: &'a Numbers,
    reset: bool,
}

/// Records a picture of the feature's; the answer of the library.
fn tell(ngx: &Ngx, list: &ID3D12GraphicsCommandList7, f: &Feature, told: &Told) -> Result<(), String> {
    let map = Map(f.params as *mut Params);
    let or_none = |t: Option<&ID3D12Resource>| t.map_or(std::ptr::null_mut(), |t| t.as_raw());
    map.resource(c"Color", told.color.as_raw());
    map.resource(c"Output", told.out.as_raw());
    map.resource(c"Depth", told.depth.as_raw());
    map.resource(c"MotionVectors", told.vectors.as_raw());
    // A feature created with auto exposure can outlive the frame that had no
    // exposure texture. Keep its exposure source consistent across that gap.
    map.resource(c"ExposureTexture", or_none(told.exposure.filter(|_| !f.auto_exposure)));
    map.resource(c"DLSS.Input.Bias.Current.Color.Mask", or_none(told.mask));
    let numbers = told.numbers;
    static SCALE: OnceLock<Option<String>> = OnceLock::new();
    let asked = SCALE.get_or_init(|| std::env::var("LARP_DLSS_EXPOSURE_SCALE").ok());
    for (name, value) in [
        (c"Jitter.Offset.X", numbers.jitter[0]),
        (c"Jitter.Offset.Y", numbers.jitter[1]),
        (c"MV.Scale.X", numbers.vectors_scale[0]),
        (c"MV.Scale.Y", numbers.vectors_scale[1]),
        (c"Sharpness", 0.0),
        (c"DLSS.Pre.Exposure", numbers.before_exposure),
        (c"DLSS.Exposure.Scale", exposure_scale(f.auto_exposure, asked.as_deref())),
        (c"FrameTimeDeltaInMsec", numbers.milliseconds),
    ] {
        map.f32(name, value);
    }
    map.i32(c"Reset", i32::from(told.reset));
    map.u32(c"DLSS.Render.Subrect.Dimensions.Width", told.render[0]);
    map.u32(c"DLSS.Render.Subrect.Dimensions.Height", told.render[1]);
    // SAFETY: an open list of ours; the feature and the textures stay for as long as the card needs them.
    let said = unsafe { frame_call(ngx)(list.as_raw(), f.handle as *const c_void, map.0, std::ptr::null()) };
    evaluation_result(said, f.accepted, f.rays)
}

/// What Ray Reconstruction is told on top of that. `paths`: where the light of the picture is VIPT's.
fn tell_guides(f: &Feature, found: &rr::Found, guides: Option<&rr::Guides>, paths: Option<&vipt::guides::Told>, evaluate: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let map = Map(f.params as *mut Params);
    if let Some(guides) = guides {
        let names = [c"DLSS.Input.DiffuseAlbedo", c"DLSS.Input.SpecularAlbedo", c"GBuffer.Normals", c"DLSSD.SpecularHitDistance"];
        names.iter().zip(&guides.surfaces).for_each(|(name, guide)| map.resource(name, guide.as_raw()));
        map.resource(c"GBuffer.SpecularMvec", found.specular_motion().map_or(std::ptr::null_mut(), |t| t.as_raw()));
    }
    map.resource(c"GBuffer.Roughness", std::ptr::null_mut());
    if let Some(paths) = paths {
        paths.names.iter().for_each(|(name, texture)| map.resource(name, texture.as_raw()));
        // (With how far these rays went and the camera it finds itself how mirrored things move.)
        map.resource(c"GBuffer.SpecularMvec", std::ptr::null_mut());
    } else if vipt::seen() {
        // (A name keeps what it was given last, and that is gone soon after. Each time: a picture that came to nothing may have been the first without.)
        map.resource(vipt::guides::RESPONSE, std::ptr::null_mut());
    }
    // (It reads them during the call.)
    let camera = found.view.as_ref().map(|view| (view.of_world(), view.projection));
    map.pointer(c"WorldToViewMatrix", camera.as_ref().map_or(std::ptr::null(), |c| c.0.as_ptr().cast()));
    map.pointer(c"ViewToClipMatrix", camera.as_ref().map_or(std::ptr::null(), |c| c.1.as_ptr().cast()));
    evaluate()
}

fn once(why: &str) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = held(&SAID);
    if said.len() < 40 && !said.iter().any(|s| s == why) {
        tracing::warn!("upscaler: a picture without it: {why}");
        said.push(why.to_owned());
    }
}

extern "system" fn dispatch(context: *mut usize, desc: *const u8) -> u32 {
    if context.is_null() || desc.is_null() {
        return WRONG;
    }
    // SAFETY: a description of the engine's.
    if unsafe { field::<u64>(desc, 0) } != 0x1_0001 {
        return UNKNOWN;
    }
    // SAFETY: as above.
    let (name, token) = unsafe { (context.read(), field::<usize>(desc, 0x10)) };
    let mut done = None;
    super::hooks::recording(token, |r| {
        // SAFETY: this thread records into the context; the description is there for the call.
        done = Some(unsafe { evaluate(r, name, desc) });
    });
    match done.unwrap_or_else(|| Err("no list of the engine's was found for it".to_owned())) {
        Ok(()) => {
            EVALUATED.fetch_add(1, Relaxed);
            DONE
        }
        Err(why) => {
            once(&why);
            FAILED
        }
    }
}

/// Counts successful upscaler evaluations so presents can tell whether upscaling ran.
static EVALUATED: AtomicU64 = AtomicU64::new(0);

pub(super) fn evaluated() -> u64 {
    EVALUATED.load(Relaxed)
}

/// The recorder has not called back.
fn no_list<T>() -> Result<T, String> {
    Err("no list to be had".to_owned())
}

/// A cached overlap target can outlive the picture or a change in the input path.
/// Any original binding still needs its snapshot, even if another slot with the
/// same texture ID already has a private copy.
fn needs_snapshot(id: u32, late: bool, rays_only: impl FnOnce() -> bool, originals: &[Option<u32>; 4]) -> bool {
    late || originals.contains(&Some(id)) || !rays_only()
}

/// XeSS takes no masks. Once sanitized, color and motion are read only from the private copies.
#[cfg(test)]
fn xess_reads<T: Copy>([color, depth, vectors, exposure, light, through]: [Option<T>; 6], [a, b]: [Option<T>; 2], optimize: bool) -> [Option<T>; 8] {
    if optimize {
        [a.or(color), depth, b.or(vectors), exposure, None, None, None, None]
    } else {
        [color, depth, vectors, exposure, light, through, a, b]
    }
}

/// Builds the unique enhanced-barrier transitions for XeSS's inputs and output.
/// Engine textures rest at `Is::Home`, while private sanitized copies rest at `sanitize_home`
/// (`Is::Input` when `LARP_PC_DLSS_SANITIZE_BATCH` is enabled).
fn xess_barriers<T: PartialEq + Copy>(
    out: T,
    engine: impl IntoIterator<Item = T>,
    clean: impl IntoIterator<Item = T>,
    sanitize_home: Is,
) -> ([(T, Is, Is); 9], usize) {
    let mut changes = [(out, Is::Home, Is::Written); 9];
    let mut count = 1;
    let mut push = |texture: T, from: Is| {
        if !changes[..count].iter().any(|&(seen, ..)| seen == texture) {
            changes[count] = (texture, from, Is::Read);
            count += 1;
        }
    };
    for t in engine {
        push(t, Is::Home);
    }
    for t in clean {
        push(t, sanitize_home);
    }
    (changes, count)
}

/// # Safety
/// The recorder's context is this thread's, and `desc` is the engine's description of a picture.
unsafe fn evaluate(r: &mut Recorder, name: usize, desc: *const u8) -> Result<(), String> {
    let renderer = r.renderer();
    rr::watch(&renderer);
    LISTS.get_or_init(|| renderer.lists.clone());
    // SAFETY: fields of the description, by its header.
    let at = |offset: usize| unsafe { field::<usize>(desc, offset) };
    // SAFETY: as above.
    let pair = |offset: usize| unsafe { field::<[u32; 2]>(desc, offset) };
    // SAFETY: as above.
    let number = |offset: usize| unsafe { field::<f32>(desc, offset) };
    let texture = |offset: usize, what: &str| renderer.texture(at(offset), offset == 0x138).ok_or_else(|| format!("there is no {what} (object {:#x})", at(offset)));
    let (color, depth, vectors, out) = (texture(0x18, "picture")?, texture(0x48, "depth")?, texture(0x78, "movement")?, texture(0x138, "place for it")?);
    let exposure = renderer.textures.get(at(0xA8));
    let (render, output) = (pair(0x178), pair(0x180));
    let supplied = Numbers {
        jitter: [number(0x168), number(0x16C)],
        vectors_scale: [number(0x170), number(0x174)],
        milliseconds: number(0x190),
        before_exposure: number(0x194),
    };
    let numbers = supplied.sound();
    let jitter = numbers.jitter;
    // SAFETY: as above.
    let reset = unsafe { field::<u8>(desc, 0x198) } != 0;
    let mut all = held(&CONTEXTS);
    let asked = all.as_mut().and_then(|all| all.get_mut(&name)).ok_or("the engine did not begin with it")?;
    if let Some(Other::Anr(context)) = &mut asked.other {
        let engines = anr::Engines {
            color: &color,
            depth: &depth,
            vectors: &vectors,
            out: &out,
            exposure: exposure.as_ref(),
            masks: [0xD8, 0x108].map(|offset| renderer.textures.get(at(offset))),
            output,
            numbers,
            said: super::generate::Said {
                render,
                vectors_size: if asked.flags & VECTORS_AT_OUTPUT != 0 { output } else { render },
                vectors_scale: numbers.vectors_scale,
                jitter,
                reset: reset || supplied != numbers,
                planes: [number(0x19C), number(0x1A0)],
                fov: number(0x1A4),
                inverted: asked.flags & DEPTH_INVERTED != 0,
                vectors_jittered: asked.flags & VECTORS_JITTERED != 0,
            },
        };
        // SAFETY: the caller's.
        return unsafe { anr::picture(context, r, &renderer, &engines) };
    }
    let reset = if asked.other.is_none() {
        let frame = renderer.space.frames();
        dlss_resets::watch(&dlss_resets::Picture { context: name, frame, last: asked.last_frame, asked: reset, supplied, sound: numbers });
        asked.begin_picture(frame, reset || supplied != numbers)
    } else {
        reset
    };
    let area = if asked.flags & VECTORS_AT_OUTPUT != 0 { output } else { render };
    let valid = [(&color, render), (&depth, render), (&vectors, area), (&out, output)].into_iter().all(|(t, size)| dlss_inputs::fits(t, size));
    if asked.other.is_none() && (!valid || [&color, &depth, &vectors].iter().any(|t| t.resource == out.resource)) {
        asked.last = None;
        asked.rebuilt = None;
        return Err("invalid upscaler texture extent or aliased output".into());
    }
    // (Nought where the engine has no such mask.)
    let policy = Masks::now().wants();
    let wants = |i: usize| asked.other.is_some() || policy[i];
    let mut masks = [(0, 0xD8), (1, 0x108)].map(|(i, offset)| if wants(i) { renderer.textures.get(at(offset)) } else { None });
    if asked.other.is_none() {
        for mask in &mut masks {
            mask.take_if(|t| t.resource == out.resource || dlss_inputs::mask_format(t, render).is_none());
        }
        if masks[1].as_ref().is_some_and(|b| masks[0].as_ref().is_some_and(|a| a.id == b.id)) {
            masks[1] = None;
        }
    }
    let exposure = exposure.filter(|t| asked.other.is_some() || (asked.flags & AUTO_EXPOSURE == 0 && t.resource != out.resource && dlss_inputs::exposure(t)));
    let auto_exposure = asked.flags & AUTO_EXPOSURE != 0 || exposure.is_none();
    let request = Request::of(asked.flags, asked.most, render, output, auto_exposure);
    if asked.other.is_none() {
        rr::shows(request.render, output);
    }
    let fits = |f: &Feature, model: Option<u32>| {
        f.model == model && f.output == output && f.quality == request.quality && render[0] <= f.render[0] && render[1] <= f.render[1] && exposure_fits(f.auto_exposure, f.rays, auto_exposure)
    };
    let sr_key = (render, output, asked_model());
    // (Those made ahead: whoever makes them is waited for only if there is nothing else.)
    if asked.other.is_none() {
        asked.poll_return(sr_key);
        let nothing = asked.feature.is_none() && asked.rays.is_none();
        let ahead = asked.ahead.clone();
        let there = if nothing { Some(held_here(&ahead)) } else { ahead.try_lock().ok() };
        if let Some(mut there) = there {
            for (mine, theirs) in [(&mut asked.rays, there.rays.take()), (&mut asked.feature, there.feature.take())] {
                if mine.is_none() { *mine = theirs } else { leave(theirs) }
            }
        }
    }
    if !asked.feature.as_ref().is_some_and(|f| fits(f, asked_model())) {
        leave(asked.feature.take());
        asked.last = asked.last.filter(|rays| *rays);
    }
    asked.unwanted = if rr::on() { 0 } else { asked.unwanted.saturating_add(1) };
    static RELEASE: OnceLock<bool> = OnceLock::new();
    let idle = release_rr(asked.unwanted, super::card::short(), *RELEASE.get_or_init(|| says("LARP_PC_RR_RELEASE_ON_SHORT")));
    if idle || !asked.rays.as_ref().is_some_and(|f| fits(f, Some(effective_rays_model()))) {
        leave(asked.rays.take());
        asked.last = asked.last.filter(|rays| !*rays);
    }
    let refused = asked.feature.is_none() && asked.refused == Some(sr_key);
    let (hdr, vectors_at_output) = (asked.flags & HDR != 0, asked.flags & VECTORS_AT_OUTPUT != 0);
    let drawn = super::frames::drawn();
    let draws = drawn.saturating_sub(std::mem::replace(&mut asked.drawn, drawn));
    let menu = asked.other.is_none() && rr::enabled() && menu_open();
    let trim_sr = asked.idle_sr() && super::card::short() && dlss_inputs::vram_trim() && smart_sr();
    let plain_menu = menu_fallback(menu, asked.feature.is_some(), trim_sr, keep_override());
    let frame = renderer.space.frames();
    let previous = asked.reflection.take();
    let looked = (rr::on() && asked.other.is_none()).then(|| rr::find(&renderer, &rr::Wanted { render, jitter, depth: &depth, vectors: &vectors, hdr, vectors_at_output }));
    let (found, menu_or_brief) = match looked {
        Some(Ok(mut found)) => {
            if !reset && asked.last == Some(true) && asked.rays.is_some() && !raw::begins()
                && asked.flags & (VECTORS_JITTERED | DEPTH_INVERTED) == DEPTH_INVERTED {
                found.previous(previous, frame, render, numbers.vectors_scale);
            }
            asked.missed = 0;
            (Some(found), false)
        }
        Some(Err(missing)) => {
            asked.missed = asked.missed.saturating_add(1);
            let alone = asked.rays.is_some() && asked.feature.is_none() && asked.steady > 0;
            if alone && !plain_menu && !reset && asked.rebuilt.is_some_and(|last| last.stays(Rebuilt::most(), asked.missed, out.id, super::frames::now())) {
                static HELD: AtomicU64 = AtomicU64::new(0);
                if HELD.fetch_add(1, Relaxed) < 5 {
                    tracing::info!("Ray Reconstruction: its last picture stays for one more ({})", missing.why());
                }
                // (What it makes next begins anew.)
                asked.last = None;
                return Ok(());
            }
            let light = !super::frames::world_drawn() || (1..500).contains(&draws);
            let plain = asked.feature.is_none() && plain_miss(plain_ones(), asked.missed, missing.since, light, alone, smart_sr());
            (None, plain_menu || plain)
        }
        None => (None, plain_menu),
    };
    // With no SR to return to, bridge only the cold creation interval. While
    // the worker owns ONE even a quick toggle back must not wait on that lock.
    let returning = asked.returning.is_some();
    let found = found.filter(|_| !returning);
    let cold = smart_sr() && asked.other.is_none() && asked.feature.is_none() && asked.steady > 0 && !refused;
    let sr_missing = asked.other.is_none() && asked.feature.is_none() && found.is_none() && !refused;
    let plainly = menu_or_brief || returning || (found.is_none() && cold) || sr_missing;
    if refused && found.is_none() && !plainly {
        return Err("it was refused for this size and model".into());
    }
    let lists = |used: &mut Vec<_>| {
        used.clear();
        used.extend([&color, &depth, &vectors, &out].into_iter().chain(&exposure).chain(masks.iter().flatten()).chain(found.iter().flat_map(|f| f.textures())).cloned());
    };
    let mut used = room(&mut asked.used);
    lists(&mut used);
    let planes = [number(0x19C), number(0x1A0)];
    let mut done = None;
    let mut neural = None;
    let mut inputs = None;
    let said = super::generate::Said {
        render,
        vectors_size: if asked.flags & VECTORS_AT_OUTPUT != 0 { output } else { render },
        vectors_scale: numbers.vectors_scale,
        jitter,
        reset,
        planes,
        fov: number(0x1A4),
        inverted: asked.flags & DEPTH_INVERTED != 0,
        vectors_jittered: asked.flags & VECTORS_JITTERED != 0,
    };
    let vipt_picture = vipt::guides::for_picture(frame);
    let prepare = |batch: &Batch| {
        if let (Some(tracer), Some(found)) = (vipt_picture.as_ref(), found.as_ref())
            && vipt::guides::fused_enabled() && !super::pt::is_active() && !raw::goes()
        {
            let beside = rr::Beside { color: &color, masks: masks.each_ref().map(Option::as_ref), planes, inverted: said.inverted };
            // SAFETY: the same open list and home inputs used by rays_guides below.
            if let Some(paths) = unsafe { vipt::guides::tell_fused(&renderer.device, batch, tracer, found, render, &beside) } {
                let clean = dlss_inputs::clean_vectors(&renderer.device, batch, (&vectors, area));
                return (clean, Some(Ok(None)), Some(paths));
            }
        }
        let standalone = || dlss_inputs::clean(&renderer.device, batch, [(&color, render), (&vectors, area)]);
        let joint = found.is_some() && dlss_inputs::joint_guides();
        let mut clean = if joint { None } else { Some(standalone()) };
        let guides = found.as_ref().map(|found| {
            let inputs = (&color, &masks, planes, said.inverted);
            rays_guides(&renderer, batch, found, inputs, render, jitter, joint.then_some((&vectors, &mut clean)), vipt_picture.is_some())
        });
        // A guide allocation can fail before sanitization starts. SR still needs its inputs.
        let clean = clean.unwrap_or_else(standalone);
        // Full-screen VIPT replaces raw reflections directly (`putGleamRaw`); skip redundant full-res `raw_seen::keep`.
        let vipt_full = vipt_picture.is_some() && !vipt::split();
        if found.is_some() && raw::goes() && !vipt_full && !said.vectors_jittered && area == render {
            let seen = |t: &'_ Arc<super::textures::Tex>| dlss_inputs::of_numbers(t.format);
            if let (Some(c), Some(v), Some(d)) = (seen(&color), seen(&vectors), depth.view_format(0, false, 0)) {
                let drawn = raw_seen::Drawn {
                    color: (clean[0].as_ref().unwrap_or(&color.resource), c),
                    vectors: (clean[1].as_ref().unwrap_or(&vectors.resource), v),
                    depth: (&depth.resource, DXGI_FORMAT(d as i32)),
                    size: render, jitter, vectors_scale: numbers.vectors_scale, bright: numbers.before_exposure,
                    inverted: said.inverted, reset, frame, source: color.id,
                };
                if let Err(why) = raw_seen::keep(&renderer.device, batch, &drawn) {
                    once(&why);
                }
            }
        }
        let paths = guides.as_ref().and_then(|g| g.as_ref().ok()).and_then(|g| {
            let colour = clean[0].as_ref().unwrap_or(&color.resource);
            let given = vipt::guides::Given { guides: g.surfaces, mask: g.mask, colour, view: found.as_ref().and_then(|f| f.view.as_ref()) };
            // SAFETY: an open list of ours; the textures are at home in it.
            unsafe { vipt::guides::tell(&renderer.device, batch, vipt_picture.as_ref()?, render, &given) }
        });
        (clean, guides.map(|result| result.map(Some)), paths)
    };
    // Ray Reconstruction as it goes on from picture to picture, beside the engine's next frame ([`overlap`]).
    let goes_on = vipt_picture.is_some() == asked.of_paths && asked.other.is_none() && asked.last == Some(true) && asked.steady >= STEADY && !reset && !raw::begins();
    let beside = found.as_ref().filter(|_| goes_on && r.may_end_beside()).zip(asked.rays.as_ref()).zip(NGX.get());
    overlap::lives(beside.is_some());
    if let Some(((found, f), ngx)) = beside {
        let known = overlap::known();
        let mut twins = known.all();
        used.extend(twins.iter().map(|t| t.0.clone()));
        used.sort_by_key(|t| t.id);
        used.dedup_by_key(|t| t.id);
        // First what goes by textures the next frame draws anew, on the engine's queue.
        let mut made = None;
        let mut depth_copy = None;
        let mut vectors_copy = None;
        // SAFETY: the caller's.
        unsafe {
            r.aside_guides(&used, vipt_picture.is_some(), |list| {
                let _one = held(&ONE);
                let batch = Batch::new(list);
                let (clean, guides, paths) = prepare(&batch);
                inputs = super::generate::copied_with_motion(list, &depth, clean[1].as_ref().unwrap_or(&vectors.resource), said);
                neural = super::neural::copied(list, &depth, &vectors, said, inputs.as_ref().map(|i| &i.copies));
                // (Pictures between the frames are made of a copy of the depth too: one does for both.)
                depth_copy = inputs.as_ref().map(|i| &i.copies).or(neural.as_ref().map(|i| &i.copies)).filter(|_| known.is_for_rays(depth.id) && !super::sides::before("depth")).map(|c| c.depth.clone());
                if dlss_inputs::rr_gpu_opt() {
                    // A generator's unmodified motion is interchangeable only when no sanitize
                    // output exists. Warp alone may have copied just depth.
                    if clean[1].is_none() && known.twin(vectors.id, overlap::RAYS).is_some_and(|t| !t.late) && known.is_for_rays(vectors.id) {
                        vectors_copy = match &inputs {
                            Some(i) => i.moves.then(|| i.copies.vectors.clone()),
                            None => neural.as_ref().map(|i| i.copies.vectors.clone()),
                        };
                    }
                    // The overlap cache also holds previous pictures' targets. Publish only
                    // snapshots actually recorded here. Never drop a different reader's copy.
                    let reads = [
                        (paths.is_none() && clean[0].is_none()).then_some(color.id),
                        depth_copy.is_none().then_some(depth.id),
                        (clean[1].is_none() && vectors_copy.is_none()).then_some(vectors.id),
                        exposure.as_ref().map(|t| t.id),
                    ];
                    twins.retain(|(tex, twin)| needs_snapshot(tex.id, twin.late, || known.is_for_rays(tex.id), &reads));
                    twins.iter().for_each(|(tex, twin)| overlap::copy(list, &known, tex, &twin.twin));
                } else {
                    let needed = twins.iter().filter(|(tex, _)| tex.id != depth.id || depth_copy.is_none());
                    needed.for_each(|(tex, twin)| overlap::copy(list, &known, tex, &twin.twin));
                }
                made = guides.map(|result| result.map(|guides| (clean, guides, paths)));
            });
        }
        if let Some(inputs) = inputs.take() {
            super::generate::recorded(r.last(), inputs);
        }
        if let Some(inputs) = neural.take() {
            super::neural::recorded(r.last(), inputs);
        }
        let mut reads = room(&mut asked.reads);
        let made = made.unwrap_or_else(no_list).and_then(|(clean, guides, paths)| {
            let turned = std::mem::replace(&mut asked.of_paths, paths.is_some()) != paths.is_some();
            // (Of the engine's own textures it reads copies too, once it was seen that the next frame waited for one.)
            let mut seen = |tex: &Arc<super::textures::Tex>, ours: Option<&ID3D12Resource>| {
                let copy = ours.or_else(|| known.twin(tex.id, overlap::RAYS).filter(|t| !t.late).map(|t| &t.twin)).cloned();
                copy.unwrap_or_else(|| {
                    reads.push(tex.id);
                    tex.resource.clone()
                })
            };
            let color = seen(&color, paths.as_ref().map(|p| &p.colour).or(clean[0].as_ref()));
            let depth = seen(&depth, depth_copy.as_ref());
            let vectors = seen(&vectors, clean[1].as_ref().or(vectors_copy.as_ref()));
            let exposure = exposure.as_ref().map(|t| seen(t, None));
            let mut done = None;
            let record = |list: &ID3D12GraphicsCommandList7| {
                let _one = held(&ONE);
                let prepared = sharpen::between(&renderer.device, &out, output, hdr);
                let between = prepared.as_ref().map(|p| &p.texture);
                turn_pair(list, [Some(&out.resource), between], Is::Home, Is::Written);
                let told = Told {
                    color: &color,
                    depth: &depth,
                    vectors: &vectors,
                    exposure: exposure.as_ref(),
                    mask: paths.as_ref().map(|p| &p.mask).or_else(|| guides.as_ref().and_then(|g| g.mask)),
                    out: between.unwrap_or(&out.resource),
                    render,
                    numbers: &numbers,
                    reset: turned,
                };
                let told = tell_guides(f, found, guides.as_ref(), paths.as_ref(), || tell(ngx, list, f, &told));
                sharpen::finish(&renderer.device, list, prepared.as_ref(), &out, told.is_ok());
                done = Some(told);
            };
            // SAFETY: the caller's.
            unsafe { r.alone(&reads, &[out.id], twins.into_iter().map(|t| t.1).collect(), record) };
            done.unwrap_or_else(no_list)
        });
        done_with(&mut asked.reads, reads);
        match made {
            Ok(()) => {
                asked.reflection = found.history(frame, render);
                rr::made();
                raw::made(true);
                raw_shadows::took(true, renderer.space.frames());
                vipt::pictured(render, frame, true);
                asked.reconstructed();
                done_with(&mut asked.used, used);
                return Ok(());
            }
            Err(why) => {
                asked.last = None;
                once(&format!("beside the next frame: {why}"));
            }
        }
        // (Now without the copies.)
        lists(&mut used);
    }
    let record = |list: &ID3D12GraphicsCommandList7| {
        let batch = Batch::new(list);
        if let Some(context) = &mut asked.other {
            let textures = [Some(&color), Some(&depth), Some(&vectors), exposure.as_ref(), masks[0].as_ref(), masks[1].as_ref()].map(|t| t.map(|t| &t.resource));
            let clean = if dlss_inputs::cleans_for_others() { dlss_inputs::clean(&renderer.device, &batch, [(&color, render), (&vectors, area)]) } else { [None, None] };
            // (AMD's library turns them itself.)
            let ours = matches!(context, Other::Xess(_));
            let (mut changes, count) = if ours {
                let engine = if pipe_opt() {
                    [
                        clean[0].is_none().then_some(textures[0]).flatten(),
                        textures[1],
                        clean[1].is_none().then_some(textures[2]).flatten(),
                        textures[3],
                        None,
                        None,
                    ]
                } else {
                    textures
                };
                xess_barriers(
                    &out.resource,
                    engine.into_iter().flatten(),
                    clean.iter().flatten(),
                    dlss_inputs::input_home(),
                )
            } else {
                ([(&out.resource, Is::Home, Is::Written); 9], 0)
            };
            if ours {
                turn_batch(list, &changes[..count]);
            }
            let [a, b, c, d, e, f] = textures;
            let (a, c) = (clean[0].as_ref().or(a), clean[1].as_ref().or(c));
            // SAFETY: the engine's description; an open list of ours, which keeps the textures.
            let made = unsafe {
                match context {
                    Other::Fsr(context) => context.record(list, desc, [a, b, c, d, e, f, Some(&out.resource)], sharpen::strength()),
                    Other::Xess(context) => {
                        let picture = xess::Picture {
                            color: a.unwrap_or(&color.resource),
                            depth: &depth.resource,
                            vectors: c.unwrap_or(&vectors.resource),
                            exposure: d,
                            out: &out.resource,
                            jitter: if xess_negates() { jitter.map(|j| -j) } else { jitter },
                            vectors_scale: numbers.vectors_scale,
                            before_exposure: numbers.before_exposure,
                            render,
                            output,
                            reset,
                        };
                        context.record(list, &picture)
                    }
                    Other::Anr(_) => Err("it has a way of its own".to_owned()),
                }
            };
            if ours {
                for (_, before, after) in &mut changes[..count] {
                    std::mem::swap(before, after);
                }
                turn_batch(list, &changes[..count]);
            }
            if made.is_ok() {
                inputs = super::generate::copied_with_motion(list, &depth, clean[1].as_ref().unwrap_or(&vectors.resource), said);
            }
            done = Some(made);
            neural = super::neural::copied(list, &depth, &vectors, said, inputs.as_ref().map(|i| &i.copies));
            return;
        }
        let Some(ngx) = NGX.get() else {
            done = Some(Err("neither FSR nor DLSS is there".into()));
            return;
        };
        // A plain pass calls no NGX entry points. In particular it must not
        // block behind the worker that is building SR for a later frame.
        let mut one = (!plainly).then(|| held(&ONE));
        // (To be sharpened, the picture goes into a texture of ours first.)
        let prepared = sharpen::between(&renderer.device, &out, output, hdr);
        let between = prepared.as_ref().map(|p| &p.texture);
        turn_pair(list, [Some(&out.resource), between], Is::Home, Is::Written);
        // The plain shader clamps +Inf to 65000. Sanitize before interpolation
        // as well as before NGX, including a fallback if the plain pass fails.
        let (clean, guides, paths) = prepare(&batch);
        // If NGX refuses RR, plain/SR must still see finite colour. The fused pass
        // has already produced it in RGBA16F, regardless of the engine's format.
        let fused = matches!(&guides, Some(Ok(None)));
        let source = clean[0].as_ref().or_else(|| paths.as_ref().filter(|_| fused).map(|p| &p.colour)).unwrap_or(&color.resource);
        let target = between.unwrap_or(&out.resource);
        // What both of its kinds are told; the answer of the library.
        let mut history_reset = true;
        let mut make = |f: &Feature, fresh: bool, mask: Option<&ID3D12Resource>, colour: &ID3D12Resource| {
            let told = Told {
                color: colour,
                depth: &depth.resource,
                vectors: clean[1].as_ref().unwrap_or(&vectors.resource),
                exposure: exposure.as_ref().map(|t| &t.resource),
                mask,
                out: target,
                render,
                numbers: &numbers,
                reset: reset || fresh,
            };
            history_reset = told.reset;
            tell(ngx, list, f, &told)
        };
        let made: Result<(), String> = (|| {
            if let (Some(found), Some(guides)) = (&found, guides) {
                let made = (|| {
                    let guides = guides?;
                    if asked.rays.is_none() {
                        asked.rays = Some(feature(ngx, list.as_raw(), request, true)?);
                    }
                    let f = asked.rays.as_ref().ok_or("it is not made")?;
                    let turned = std::mem::replace(&mut asked.of_paths, paths.is_some()) != paths.is_some();
                    let (colour, mask) = paths.as_ref().map_or((source, guides.as_ref().and_then(|g| g.mask)), |p| (&p.colour, Some(&p.mask)));
                    tell_guides(f, found, guides.as_ref(), paths.as_ref(), || make(f, asked.last != Some(true) || raw::begins() || turned, mask, colour))
                })();
                match made {
                    Ok(()) => {
                        asked.reflection = found.history(frame, render);
                        rr::made();
                        raw::made(true);
                        raw_shadows::took(true, renderer.space.frames());
                        vipt::pictured(render, frame, true);
                        asked.rebuilt = Some(Rebuilt { texture: out.id, shown: super::frames::now() });
                        asked.reconstructed();
                        return Ok(());
                    }
                    Err(why) => {
                        // NGX can fail after recording UAV writes. Order them
                        // before plain/SR reuses the same target on this list.
                        turn_batch(list, &[(target, Is::Written, Is::Written)]);
                        rr::refused(&why);
                    }
                }
            }
            asked.rebuilt = None;
            let need_sr = asked.feature.is_none() && !refused;
            if plainly || cold || plain_menu || need_sr {
                let format = |f| super::passes::plain(DXGI_FORMAT(f as i32));
                let source_format = if fused { DXGI_FORMAT_R16G16B16A16_FLOAT } else { format(color.format) };
                if dlss_inputs::large(&renderer.device, list, (source, source_format), (target, format(out.format)), render, output) {
                    // (What comes next begins anew.)
                    asked.last = None;
                    raw_shadows::took(false, 0);
                    if plain_menu {
                        leave(asked.feature.take());
                    }
                    if (cold || need_sr) && !returning && !menu_or_brief && !menu {
                        raw::made(false);
                        if !asked.start_return(&renderer.device, request, sr_key) {
                            asked.steady = 0;
                        }
                    } else {
                        raw::without_rr("plain_upscale");
                    }
                    return Ok(());
                }
            }
            // A failed plain pass must still produce a picture via the normal SR path.
            one.get_or_insert_with(|| held(&ONE));
            asked.steady = 0;
            raw::made(false);
            raw_shadows::took(false, 0);
            if refused {
                return Err("it was refused for this size and model".into());
            }
            // Only steady SR has no intervening SDK, guide or fallback pass that
            // could have rebound the heap since sanitization.
            let reuse = dlss_inputs::rr_gpu_opt() && found.is_none() && !plainly && !cold && asked.feature.is_some();
            if asked.feature.is_none() {
                // Always create SR off the engine command list on a dedicated queue + fence.
                drop(one.take());
                let created = feature_alone(&renderer.device, request, false);
                // SAFETY: restore the renderer's descriptor heaps on the aside list after creation;
                // `reuse` is false here so subsequent compute passes also rebind their root signatures.
                unsafe { list.SetDescriptorHeaps(&renderer.views.heaps()) };
                one.get_or_insert_with(|| held(&ONE));
                match created {
                    Ok(f) => {
                        asked.feature = Some(f);
                        asked.last = None;
                    }
                    Err(why) => {
                        asked.refused = Some(sr_key);
                        return Err(why);
                    }
                }
            }
            let made = match &masks[1] {
                Some(through) => {
                    let fresh = Batch::new(list);
                    dlss_inputs::mask(&renderer.device, if reuse { &batch } else { &fresh }, masks[0].as_ref(), through, render)
                }
                None => None,
            };
            let mask = made.as_ref().or(masks[0].as_ref().map(|m| &m.resource));
            let done = make(asked.feature.as_ref().ok_or("it is not made")?, asked.last != Some(false), mask, source);
            asked.last = done.is_ok().then_some(false);
            vipt::pictured(render, frame, false);
            done
        })();
        sharpen::finish(&renderer.device, list, prepared.as_ref(), &out, made.is_ok());
        if made.is_ok() {
            // The engine does not know about a plain bridge, an RR/SR switch or
            // a raw-ray restart. FG and neural history need the same cut as NGX.
            let said = super::generate::Said { reset: history_reset || asked.last.is_none(), ..said };
            inputs = super::generate::copied_with_motion(list, &depth, clean[1].as_ref().unwrap_or(&vectors.resource), said);
            neural = super::neural::copied(list, &depth, &vectors, said, inputs.as_ref().map(|i| &i.copies));
        } else {
            asked.last = None;
        }
        done = Some(made);
    };
    // SAFETY: the caller's.
    unsafe { r.aside_guides(&used, vipt_picture.is_some(), record) };
    done_with(&mut asked.used, used);
    if let Some(inputs) = inputs {
        super::generate::recorded(r.last(), inputs);
    }
    if let Some(inputs) = neural {
        super::neural::recorded(r.last(), inputs);
    }
    done.unwrap_or_else(no_list)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for SDK destruction, which may call code that needs the retirement lock.
    struct RetiredProbe {
        releases: Arc<AtomicUsize>,
        others: std::sync::Weak<Mutex<Vec<(Instant, RetiredProbe)>>>,
    }

    impl Drop for RetiredProbe {
        fn drop(&mut self) {
            if let Some(others) = self.others.upgrade() {
                assert!(others.try_lock().is_ok(), "destroyed under the retirement lock");
            }
            self.releases.fetch_add(1, Relaxed);
        }
    }

    fn retired_probe(others: &Arc<Mutex<Vec<(Instant, RetiredProbe)>>>, at: Instant) -> Arc<AtomicUsize> {
        let releases = Arc::new(AtomicUsize::new(0));
        held_here(others).push((at, RetiredProbe { releases: releases.clone(), others: Arc::downgrade(others) }));
        releases
    }

    #[test]
    fn reset_releases_completed_sr_and_rr_before_replacement_without_waiting_a_frame() {
        let one = Mutex::new(());
        let at = Instant::now();
        let left = Mutex::new(vec![(at, 1, 11), (at, 2, 22)]);
        let mut freed = Vec::new();
        let mut release = |handle, params| {
            assert!(left.try_lock().is_ok(), "NGX may call back into the renderer");
            assert!(one.try_lock().is_err(), "serialize against NGX creation and evaluation");
            freed.push((handle, params));
        };
        // The engine destroys the context before the last list lands.
        release_ready(&left, &one, |_| false, &mut release);
        assert_eq!(held_here(&left).len(), 2);
        // Target teardown drained the queues. Creation can reclaim both immediately.
        release_ready(&left, &one, |when| when == at, &mut release);
        assert!(held_here(&left).is_empty());
        release_ready(&left, &one, |_| true, &mut release);
        assert_eq!(freed, [(1, 11), (2, 22)]);
    }

    #[test]
    fn reset_leaves_busy_ngx_and_unfinished_lists_for_the_frame_sweep() {
        let one = Mutex::new(());
        let latest = Instant::now();
        let first = latest - GONE * 2;
        let left = Mutex::new(vec![(first, 1, 11), (latest, 2, 22)]);
        let busy = held_here(&one);
        release_ready(&left, &one, |_| true, |_, _| panic!("NGX is busy"));
        assert_eq!(held_here(&left).len(), 2);
        drop(busy);

        let mut freed = Vec::new();
        release_ready(&left, &one, |when| when < latest, |h, p| freed.push((h, p)));
        assert_eq!(freed, [(1, 11)]);
        assert_eq!(*held_here(&left), [(latest, 2, 22)]);
        release_ready(&left, &one, |_| true, |h, p| freed.push((h, p)));
        assert_eq!(freed, [(1, 11), (2, 22)]);
    }

    #[test]
    fn an_other_retired_before_first_evaluation_is_polled_with_the_installed_lists() {
        // A local stand-in for the renderer's lists and the once-installed monitor.
        let renderer = Arc::new(AtomicBool::new(false));
        let lists = OnceLock::new();
        super::super::start::install_watched(&renderer, |_| Ok(()), |r| {
            assert!(lists.set(r.clone()).is_ok());
        }).unwrap();

        // Creation and destruction need not have recorded an evaluation at all.
        let others = Arc::new(Mutex::new(Vec::new()));
        let releases = retired_probe(&others, Instant::now());
        let poll = || {
            if let Some(lists) = lists.get() {
                sweep_with(&others, None, |_| lists.load(Acquire));
            }
        };

        poll();
        assert_eq!(releases.load(Relaxed), 0, "unfinished lists");
        renderer.store(true, Release);
        poll();
        assert_eq!(releases.load(Relaxed), 1, "no evaluation was needed to install the list monitor");
        assert!(Arc::ptr_eq(lists.get().unwrap(), &renderer));
        poll();
        assert_eq!(releases.load(Relaxed), 1);
    }

    #[test]
    fn a_failed_renderer_installation_does_not_bind_its_lists() {
        let renderer = Arc::new(AtomicBool::new(false));
        let lists = OnceLock::new();
        let result = super::super::start::install_watched(&renderer, |_| Err("installation failed".into()), |r| {
            assert!(lists.set(r.clone()).is_ok());
        });
        assert_eq!(result, Err("installation failed".into()));
        assert!(lists.get().is_none());
    }

    #[test]
    fn a_retired_other_is_released_without_ngx_once_its_lists_are_through() {
        let others = Arc::new(Mutex::new(Vec::new()));
        let at = Instant::now();
        let releases = retired_probe(&others, at);

        sweep_with(&others, None, |when| when == at);
        assert_eq!(releases.load(Relaxed), 1);
        assert!(held_here(&others).is_empty());
        sweep_with(&others, None, |_| true);
        assert_eq!(releases.load(Relaxed), 1);
    }

    #[test]
    fn an_old_other_stays_while_any_referencing_list_is_not_through() {
        let others = Arc::new(Mutex::new(Vec::new()));
        let recent = Instant::now();
        let old = recent - GONE * 2;
        let pending = retired_probe(&others, old);
        let complete = retired_probe(&others, recent);

        sweep_with(&others, None, |_| false);
        assert_eq!(pending.load(Relaxed), 0);
        assert_eq!(complete.load(Relaxed), 0);

        sweep_with(&others, None, |when| when == recent);
        assert_eq!(pending.load(Relaxed), 0);
        assert_eq!(complete.load(Relaxed), 1);
        assert_eq!(held_here(&others).len(), 1);

        sweep_with(&others, None, |_| true);
        assert_eq!(pending.load(Relaxed), 1);
        assert!(held_here(&others).is_empty());
    }

    #[test]
    fn xess_transitions_only_the_selected_inputs_even_with_partial_sanitization() {
        let textures = [1, 2, 3, 4, 5, 6].map(Some);
        for a in [None, Some(7)] {
            for b in [None, Some(8)] {
                let reads = |opt| xess_reads(textures, [a, b], opt).into_iter().flatten().collect::<Vec<_>>();
                assert_eq!(reads(true), [a.unwrap_or(1), 2, b.unwrap_or(3), 4]);
                assert_eq!(reads(false), (1..=6).chain(a).chain(b).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn xess_barriers_restore_sanitized_copies_to_their_own_resting_state() {
        for sanitize_home in [Is::Input, Is::Home] {
            let (changes, count) = xess_barriers(99, [1, 2, 3, 4, 2], [7, 8], sanitize_home);
            assert_eq!(
                &changes[..count],
                &[
                    (99, Is::Home, Is::Written),
                    (1, Is::Home, Is::Read),
                    (2, Is::Home, Is::Read),
                    (3, Is::Home, Is::Read),
                    (4, Is::Home, Is::Read),
                    (7, sanitize_home, Is::Read),
                    (8, sanitize_home, Is::Read),
                ]
            );
            let restored: Vec<_> = changes[..count].iter().map(|&(t, from, to)| (t, to, from)).collect();
            assert_eq!(restored[5], (7, Is::Read, sanitize_home));
            assert_eq!(restored[6], (8, Is::Read, sanitize_home));
        }
    }

    #[test]
    fn native_frame_api_publishes_once_and_follows_client_lifetime() {
        unsafe extern "C" fn driver(_: *mut c_void, _: *const c_void, _: *const Params, _: *const c_void) -> u32 {
            1
        }
        unsafe extern "C" fn client(list: *mut c_void, f: *const c_void, p: *const Params, cb: *const c_void) -> u32 {
            // SAFETY: the test driver accepts these arguments.
            unsafe { driver(list, f, p, cb) + 10 }
        }
        let table: FrameTable = std::array::from_fn(|_| AtomicUsize::new(0));
        let original = driver as Evaluate as usize;
        let callback = client as Evaluate as usize;
        let entries = [1, 2, 3, 4, original, 6];
        let run = || {
            // SAFETY: only the two functions above can be selected here.
            unsafe { frame_evaluator(&table, driver)(std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null()) }
        };
        assert_eq!(run(), 1);
        assert!(!publish_api(&table, [1, 2, 3, 4, original, 0]));
        assert!(table.iter().all(|slot| slot.load(Acquire) == 0));
        assert!(publish_api(&table, entries));
        assert_eq!(table.each_ref().map(|slot| slot.load(Acquire)), entries);
        assert_eq!(run(), 1);
        assert_eq!(table[4].compare_exchange(original, callback, AcqRel, Acquire), Ok(original));
        assert!(!publish_api(&table, entries));
        assert_eq!(run(), 11);
        assert_eq!(table[4].compare_exchange(callback, original, AcqRel, Acquire), Ok(callback));
        assert_eq!(run(), 1);
    }

    #[test]
    fn only_unread_rr_snapshots_can_be_omitted() {
        // Clean color and private depth, original motion and exposure.
        let reads = [None, None, Some(3), Some(1)];
        let needed = |id, late, only| needs_snapshot(id, late, || only, &reads);
        assert!(needed(1, false, true)); // exposure aliases the original color
        assert!(!needed(2, false, true));
        assert!(needed(3, false, true));
        assert!(!needed(4, false, true)); // previous picture
        assert!(needed(4, true, true));
        assert!(needed(4, false, false));
    }

    #[test]
    fn only_successful_evaluations_change_the_active_model_and_denoiser() {
        let saved = (LAST_MODEL.load(Relaxed), last_was_rays());
        evaluation_result(1, PRESET_M, false).unwrap();
        assert_eq!((model_letter().as_deref(), last_was_rays()), (Some("M"), false));
        evaluation_result(1, RAYS_E, true).unwrap();
        assert!(evaluation_result(0xBAD0_0001, PRESET_K, false).is_err());
        assert_eq!((model_letter().as_deref(), last_was_rays()), (Some("E"), true));
        evaluation_result(1, RAYS_E, false).unwrap();
        assert_eq!((model_letter().as_deref(), last_was_rays()), (Some("E"), false));
        LAST_MODEL.store(saved.0, Relaxed);
        LAST_WAS_RAYS.store(saved.1, Relaxed);
    }

    #[test]
    fn a_film_or_plain_picture_breaks_the_rr_streak_and_invalidates_the_held_output() {
        let mut asked = Asked::default();
        for frame in 1..=STEADY {
            assert!(!asked.begin_picture(frame.into(), false));
            asked.reconstructed();
        }
        assert_eq!(asked.steady, STEADY);
        asked.rebuilt = Some(Rebuilt { texture: 1, shown: 1 });
        assert!(asked.begin_picture(1200, false));
        assert!(asked.last.is_none() && asked.rebuilt.is_none());
        asked.reconstructed();
        assert_eq!(asked.steady, 1);
        assert!(!asked.begin_picture(1201, false));
        asked.last = None; // plain bridge while the SR worker owns NGX
        assert!(!asked.begin_picture(1202, false));
        asked.reconstructed();
        assert_eq!(asked.steady, 1);
        assert!(asked.begin_picture(1203, true));
        assert!(asked.last.is_none());
    }

    #[test]
    fn pressure_releases_only_inactive_rr_without_waiting_for_idle() {
        assert!(!release_rr(0, true, true));
        assert!(release_rr(1, true, true));
        assert!(!release_rr(1, false, true));
        assert!(!release_rr(1, true, false));
        assert!(release_rr(UNWANTED, false, false));
    }

    #[test]
    fn rr_starts_without_sr_unless_prewarm_was_requested() {
        assert!(!prewarm_sr(true, true, None, None));
        assert!(prewarm_sr(false, true, None, None));
        assert!(prewarm_sr(true, false, None, None));
        assert!(prewarm_sr(true, true, Some(true), None));
        assert!(prewarm_sr(true, true, None, Some("1")));
        assert!(!prewarm_sr(true, true, Some(true), Some("off")));
    }

    #[test]
    fn photo_mode_is_not_treated_as_a_pause_menu() {
        assert!(!is_menu_state(true, true, true, false));
        assert!(is_menu_state(true, true, false, false));
        assert!(is_menu_state(true, false, true, true));
        assert!(!is_menu_state(false, true, false, true));
    }

    #[test]
    fn a_busy_map_never_needs_a_cold_sr_even_during_a_budget_pause() {
        for short in [false, true] {
            assert!(menu_fallback(true, false, short, None));
            assert!(!menu_fallback(false, false, short, None));
            assert!(!menu_fallback(true, true, short, Some(true)));
            assert_eq!(menu_fallback(true, true, short, None), short);
        }
    }

    #[test]
    fn a_menu_needs_no_sr_even_after_an_extended_pause() {
        assert!(plain_miss((3, true), 10_000, Some(10_000), true, false, true));
        assert!(plain_miss((3, true), 4, None, true, false, true), "no world yet");
        assert!(plain_miss((3, true), 4, Some(25), false, true, true));
        assert!(!plain_miss((3, false), 10_000, Some(100), true, true, true));
        assert!(plain_miss((3, true), 3, None, false, false, true));
        assert!(!plain_miss((3, true), 4, None, false, true, true), "persistently missing inputs need real SR");
        assert!(!plain_miss((3, true), 10_000, Some(10_000), false, true, true));
    }

    #[test]
    fn a_used_fallback_stays_on_large_cards_with_headroom() {
        let gib = 1u64 << 30;
        let keep_sr = |smart, memory, short| keep_sr(smart, memory, short, 0, true);
        for capacity in [8, 10, 12] {
            assert!(!keep_sr(true, Some([2 * gib, capacity * gib]), false));
        }
        assert!(keep_sr(false, Some([9 * gib, 10 * gib]), false));
        let at = 16 * gib - (1536 << 20);
        assert!(keep_sr(true, Some([at, 16 * gib]), false));
        assert!(!keep_sr(true, Some([at + 1, 16 * gib]), false));
        assert!(!keep_sr(true, Some([0, 16 * gib]), true));
        assert!(!keep_sr(true, Some([17 * gib, 16 * gib]), false));
        assert!(keep_sr(true, None, false));
    }

    #[test]
    fn an_idle_fallback_needs_three_gib_of_known_headroom() {
        let room = 16 << 30;
        let at = room - (3 << 30);
        assert!(keep_sr(true, Some([at, room]), false, 600, true));
        assert!(!keep_sr(true, Some([at + 1, room]), false, 600, true));
        assert!(keep_sr(true, Some([at + 1, room]), false, 599, true));
        assert!(keep_sr(true, Some([at + 1, room]), false, 600, false));
        assert!(keep_sr(true, None, false, 600, true));
        assert!(keep_sr(true, Some([0, 0]), false, 600, true));
    }

    #[test]
    fn sr_return_is_polled_and_refusals_do_not_loop() {
        let key = ([1280, 720], [1920, 1080], None);
        let (tx, rx) = mpsc::sync_channel(1);
        let mut asked = Asked { steady: UNWANTED, returning: Some((key, rx)), ..Asked::default() };
        asked.poll_return(key);
        assert!(asked.returning.is_some() && asked.feature.is_none());
        // First explicit failure allows one retry before latching refused.
        assert!(tx.send(SrReturn { key, result: Err("transient".into()) }).is_ok());
        asked.poll_return(key);
        assert_eq!((asked.refused, asked.sr_retries, asked.steady), (None, 1, 0));
        assert!(asked.returning.is_none() && asked.feature.is_none());

        // Second failure latches refused.
        let (tx, rx) = mpsc::sync_channel(1);
        asked.returning = Some((key, rx));
        assert!(tx.send(SrReturn { key, result: Err("refused".into()) }).is_ok());
        asked.poll_return(key);
        assert_eq!(asked.refused, Some(key));
        assert!(asked.returning.is_none() && asked.feature.is_none());

        // A disconnected (panicked) worker latches refused immediately so it does not respawn infinitely.
        let (tx, rx) = mpsc::sync_channel(1);
        asked.refused = None;
        asked.sr_retries = 0;
        asked.returning = Some((key, rx));
        drop(tx);
        asked.poll_return(key);
        assert_eq!((asked.refused, asked.steady), (Some(key), 0));
        assert!(asked.returning.is_none());

        // Changing resolution or model drops a stale in-flight mailbox cleanly and resets retries.
        let (_tx, rx) = mpsc::sync_channel(1);
        asked.sr_retries = 1;
        asked.returning = Some((key, rx));
        asked.poll_return(([1920, 1080], [3840, 2160], Some(PRESET_K)));
        assert!(asked.returning.is_none() && asked.sr_retries == 0);
    }

    #[test]
    fn sr_return_transfers_the_completed_handle_once_and_resets_history() {
        let key = ([1280, 720], [1920, 1080], None);
        let (tx, rx) = mpsc::sync_channel(1);
        let mut asked = Asked { steady: 599, last: Some(false), returning: Some((key, rx)), ..Asked::default() };
        let feature = Feature { handle: 42, params: 0, render: [1280, 720], output: [1920, 1080], auto_exposure: false, model: None, accepted: 0, rays: false, quality: 2 };
        assert!(tx.send(SrReturn { key, result: Ok(Ahead { feature: Some(feature), rays: None }) }).is_ok());
        asked.poll_return(key);
        asked.poll_return(key);
        assert!(asked.returning.is_none());
        assert_eq!(asked.last, None, "first render with new SR feature must reset history");
        assert_eq!(asked.steady, if dlss_inputs::vram_trim() { 0 } else { 599 });
        asked.steady = STEADY - 1;
        assert!(!asked.idle_sr());
        asked.steady = STEADY;
        assert!(asked.idle_sr());
        asked.last = Some(false);
        assert!(!asked.idle_sr(), "active SR must survive a short budget");
        assert_eq!(asked.feature.take().unwrap().handle, 42);
    }

    /// The cases of Tequila's own test.
    #[test]
    fn a_picture_stays_for_a_moment_only() {
        let last = Rebuilt { texture: 7, shown: 100 };
        assert!(last.stays(8, 1, 7, 100) && last.stays(8, 8, 7, 102));
        assert!(!last.stays(8, 9, 7, 101) && !last.stays(8, 1, 7, 103), "too long, by either count");
        assert!(!last.stays(0, 1, 7, 100) && !last.stays(8, 1, 8, 100), "switched off, or it is in another texture");
    }

    #[test]
    fn places_within_a_pixel_are_as_many_as_the_guide_says() {
        assert_eq!([phases(2560, 2560, false), phases(1280, 2560, false), phases(1707, 2560, false)], [8, 32, 18]);
        let all: Vec<[f32; 2]> = (1..=8).map(|i| [halton(i, 2) - 0.5, halton(i, 3) - 0.5]).collect();
        assert!(all.iter().flatten().all(|v| (-0.5..0.5).contains(v)));
        assert_eq!(all[0][0], 0.0);
    }

    #[test]
    fn ray_reconstruction_has_at_least_32_places_at_every_size() {
        // Quality, Ultra Quality, full size (DLAA).
        for drawn in [1707, 1971, 2560] {
            assert_eq!(phases(drawn, 2560, true), 32, "{drawn}");
            assert!(phases(drawn, 2560, false) < 32, "{drawn}");
        }
        // Where there are more, they stay.
        assert_eq!([phases(853, 2560, true), phases(853, 2560, false)], [73, 73]);
    }

    #[test]
    fn ray_reconstruction_is_never_left_to_find_the_exposure_and_super_resolution_is_as_before() {
        let flags = HDR | DEPTH_INVERTED;
        assert_eq!([creation_flags(flags, true, false), creation_flags(flags, false, false)], [1 | 2 | 8 | 64, 1 | 2 | 8]);
        assert_eq!([creation_flags(flags, true, true), creation_flags(flags, false, true)], [1 | 2 | 8; 2]);
        // Super Resolution made without it is made anew for a picture that needs it; Ray Reconstruction is not, or it would be at every picture.
        assert!(!exposure_fits(false, false, true) && exposure_fits(true, false, true) && exposure_fits(false, false, false));
        assert!(exposure_fits(false, true, true) && exposure_fits(false, true, false));
    }

    #[test]
    fn only_an_exposure_that_dlss_finds_itself_is_scaled() {
        assert_eq!([exposure_scale(true, None), exposure_scale(false, None)], [0.25, 1.0]);
        assert_eq!([exposure_scale(true, Some(" 1 ")), exposure_scale(true, Some("0.5")), exposure_scale(false, Some("0.5"))], [1.0, 0.5, 1.0]);
        for wrong in ["", "0", "-1", "nan", "inf", "much"] {
            assert_eq!(exposure_scale(true, Some(wrong)), 0.25, "{wrong}");
        }
    }

    #[test]
    fn a_mode_goes_by_the_part_that_is_drawn_and_the_full_size_only_by_both_sides() {
        for output in [[1920u32, 1080], [2560, 1440], [3440, 1440], [3840, 2160]] {
            for (part, mode) in [(1.0, 5), (0.77, 2), (2.0 / 3.0, 2), (0.58, 1), (0.5, 0), (1.0 / 3.0, 3)] {
                let drawn = if part == 1.0 { output } else { output.map(|n| (f64::from(n) * part / 16.0).round() as u32 * 16) };
                assert_eq!(quality(drawn, output), mode, "{output:?} at {part}");
            }
        }
        assert_eq!(quality([1920, 1072], [1920, 1080]), 2);
        let request = Request::of(0, [3840, 2160], [2560, 1440], [3840, 2160], false);
        assert_eq!((request.render, request.quality), ([3840, 2160], 2));
        assert_eq!(Request::of(0, [0, 0], [2560, 1440], [3840, 2160], false).render, [2560, 1440]);
    }

    #[test]
    fn a_model_nobody_chose_goes_by_the_card_the_mode_and_the_driver() {
        assert_eq!([models(None, false), models(None, true), models(Some(PRESET_M), true), models(Some(6), false)], [vec![13, 11], vec![11], vec![13], vec![6]]);
        assert_eq!(models(Some(u32::MAX), false), [u32::MAX]);
        assert!(["NVIDIA GeForce RTX 3080 Ti", "NVIDIA GeForce RTX 2070", "NVIDIA RTX A4000", "Quadro RTX 4000"].into_iter().all(is_older));
        let newer = ["NVIDIA GeForce RTX 4080 SUPER", "NVIDIA GeForce RTX 5070", "NVIDIA RTX 2000 Ada Generation", "AMD Radeon RX 9070"];
        assert!(!newer.into_iter().any(is_older));
        assert_eq!(newer.map(is_ada), [true, false, true, false]);
        assert!(!["NVIDIA GeForce RTX 3060", "NVIDIA GeForce RTX 2070", "Quadro RTX 4000", "NVIDIA RTX PRO 6000 Blackwell"].into_iter().any(is_ada));
        assert!(["NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA L40S"].into_iter().all(is_ada));
    }

    #[test]
    fn auto_rays_follows_pt_and_explicit_presets_stay_fixed() {
        for has_f in [false, true] {
            assert_eq!(rays_model(0, false, has_f), RAYS_D);
            assert_eq!(rays_model(0, true, has_f), if has_f { RAYS_F } else { RAYS_E });
            for preset in [RAYS_D, RAYS_E, RAYS_F] {
                assert_eq!(rays_model(preset, false, has_f), preset);
                assert_eq!(rays_model(preset, true, has_f), preset);
            }
        }
    }

    /// Run alone with LARP_PC_DLSS_RESET_RETIRE=0 and 1. Measure the two reported
    /// SR transitions at creation, before the first frame-end sweep can run.
    #[test]
    #[ignore = "needs an NVIDIA card, driver and DLSS model files"]
    fn memory_during_dlss_mode_changes() {
        use super::super::testgpu::Gpu;
        use windows::Win32::Graphics::Dxgi::*;
        let gpu = Gpu::get().expect("a card");
        prepare(&gpu.device, &super::super::nvidia_files::folders()).unwrap();
        let ngx = NGX.get().unwrap();
        // SAFETY: query the adapter of this test's device.
        let adapter: IDXGIAdapter3 = unsafe { CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap().EnumAdapterByLuid(gpu.device.GetAdapterLuid()) }.unwrap();
        let usage = || [DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL].map(|group| {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: a plain query into the test's own structure.
            unsafe { adapter.QueryVideoMemoryInfo(0, group, &mut info) }.unwrap();
            info.CurrentUsage >> 20
        });
        let early = says("LARP_PC_DLSS_RESET_RETIRE");
        let mut current = None;
        for render in [[1488, 832], [1280, 720], [848, 480]].into_iter().cycle().take(6) {
            let replacing = current.is_some();
            leave(current.take());
            // Every private creation list has already completed on its own fence.
            sweep_on_reset_with(&gpu.device, |_| true);
            assert_eq!(held(&LEFT).len(), usize::from(replacing && !early));
            let request = Request::of(HDR | DEPTH_INVERTED | AUTO_EXPOSURE, render, render, [2560, 1440], true);
            current = Some(on_a_list_of_ours(&gpu.device, |list| {
                let _one = held(&ONE);
                feature_with(ngx, list.as_raw(), request, false, Some(PRESET_K), PRESET_K, [PRESET_K; 6])
            }).unwrap());
            let during = usage();
            sweep_features(ngx, |_| true);
            assert!(held(&LEFT).is_empty());
            println!("reset retirement {early}, {render:?}, [local, shared] MiB after creation {during:?}, at frame end {:?}", usage());
        }
        leave(current);
        sweep_features(ngx, |_| true);
        assert!(held(&LEFT).is_empty());
        assert!(gpu.complaints().is_empty());
    }

    /// Both kinds for every mode, one behind the other, from where a player's files would be found; and a picture by each.
    #[test]
    #[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
    fn the_library_makes_a_picture_in_every_mode() {
        use super::super::passes::{texture, turn};
        use super::super::testgpu::Gpu;
        use windows::Win32::Graphics::Dxgi::Common::*;
        let gpu = Gpu::get().expect("a card");
        println!("{:?}", prepare(&gpu.device, &super::super::nvidia_files::folders()));
        let ngx = NGX.get().expect("the driver's part");
        println!("model F: {}", has_f());
        let output = [3840, 2160];
        for part in [1.0, 0.77, 2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0] {
            let render = if part == 1.0 { output } else { output.map(|n| (f64::from(n) * part / 16.0).round() as u32 * 16) };
            let request = Request::of(HDR | DEPTH_INVERTED, render, render, output, false);
            for rays in [false, true] {
                let began = Instant::now();
                let made = feature_alone(&gpu.device, request, rays).expect("a feature");
                let took = began.elapsed();
                let of = |size, format| texture(&gpu.device, size, format).unwrap();
                let (wide, one) = (DXGI_FORMAT_R16G16B16A16_FLOAT, [1, 1]);
                let given = [
                    (c"Color", of(render, wide)),
                    (c"Depth", of(render, DXGI_FORMAT_R32_FLOAT)),
                    (c"MotionVectors", of(render, DXGI_FORMAT_R16G16_FLOAT)),
                    (c"ExposureTexture", of(one, DXGI_FORMAT_R32_FLOAT)),
                    (c"DLSS.Input.Bias.Current.Color.Mask", of(render, DXGI_FORMAT_R8_UNORM)),
                    (c"DLSS.Input.DiffuseAlbedo", of(render, wide)),
                    (c"DLSS.Input.SpecularAlbedo", of(render, wide)),
                    (c"GBuffer.Normals", of(render, wide)),
                    (c"DLSSD.SpecularHitDistance", of(render, DXGI_FORMAT_R16_FLOAT)),
                ];
                let out = of(output, wide);
                let map = Map(made.params as *mut Params);
                given.iter().take(if rays { 9 } else { 5 }).for_each(|(name, t)| map.resource(name, t.as_raw()));
                map.resource(c"Output", out.as_raw());
                for name in [c"MV.Scale.X", c"MV.Scale.Y", c"DLSS.Pre.Exposure", c"DLSS.Exposure.Scale"] {
                    map.f32(name, 1.0);
                }
                for (name, value) in [(c"Jitter.Offset.X", 0.0), (c"Jitter.Offset.Y", 0.0), (c"Sharpness", 0.0), (c"FrameTimeDeltaInMsec", 16.0)] {
                    map.f32(name, value);
                }
                map.u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
                map.u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
                map.i32(c"Reset", 1);
                let mut said = 0;
                gpu.run(|l| {
                    turn(l, &out, Is::Home, Is::Written);
                    // SAFETY: an open list; all that is named lives until it has run.
                    said = unsafe { (ngx.evaluate)(l.as_raw(), made.handle as *const c_void, map.0, std::ptr::null()) };
                    turn(l, &out, Is::Written, Is::Home);
                });
                println!("{render:?}, mode {}, rays {rays}: {said:#x}, made in {took:?}", request.quality);
                assert!(well(said));
                let complaints = gpu.complaints();
                assert!(complaints.is_empty(), "{complaints:?}");
                // SAFETY: made by the library for us; the card is through with it.
                unsafe {
                    (ngx.release)(made.handle as *mut c_void);
                    (ngx.destroy)(made.params as *mut Params);
                }
            }
        }
    }

    /// What `rr::need` goes by: how much of the card's memory each kind takes once it has made a picture.
    #[test]
    #[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
    fn what_each_kind_takes_of_the_card_s_memory() {
        use super::super::passes::{texture, turn};
        use super::super::testgpu::Gpu;
        use windows::Win32::Graphics::Dxgi::{Common::*, *};
        let gpu = Gpu::get().expect("a card");
        prepare(&gpu.device, &super::super::nvidia_files::folders()).unwrap();
        let ngx = NGX.get().expect("the driver's part");
        // SAFETY: plain creations and questions.
        let adapter: IDXGIAdapter3 = unsafe { CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)).unwrap().EnumAdapterByLuid(gpu.device.GetAdapterLuid()) }.unwrap();
        let used = || {
            let mut said = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            // SAFETY: as above.
            unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut said) }.unwrap();
            said.CurrentUsage as i64
        };
        for output in [[1920, 1080], [2560, 1440], [3440, 1440], [3840, 2160]] {
            for part in [0.5, 2.0 / 3.0, 1.0] {
                let render = output.map(|n: u32| (f64::from(n) * part).round() as u32);
                let request = Request::of(HDR | DEPTH_INVERTED, render, render, output, false);
                for (rays, model) in [(true, RAYS_F), (true, RAYS_E), (true, 4), (false, PRESET_M), (false, PRESET_K)] {
                    let of = |size, format| texture(&gpu.device, size, format).unwrap();
                    let (wide, one) = (DXGI_FORMAT_R16G16B16A16_FLOAT, [1, 1]);
                    let given = [
                        (c"Color", of(render, wide)),
                        (c"Depth", of(render, DXGI_FORMAT_R32_FLOAT)),
                        (c"MotionVectors", of(render, DXGI_FORMAT_R16G16_FLOAT)),
                        (c"ExposureTexture", of(one, DXGI_FORMAT_R32_FLOAT)),
                        (c"DLSS.Input.Bias.Current.Color.Mask", of(render, DXGI_FORMAT_R8_UNORM)),
                        (c"DLSS.Input.DiffuseAlbedo", of(render, wide)),
                        (c"DLSS.Input.SpecularAlbedo", of(render, wide)),
                        (c"GBuffer.Normals", of(render, wide)),
                        (c"DLSSD.SpecularHitDistance", of(render, DXGI_FORMAT_R16_FLOAT)),
                    ];
                    let out = of(output, wide);
                    let before = used();
                    let made = on_a_list_of_ours(&gpu.device, |list| feature_with(ngx, list.as_raw(), request, rays, Some(model), model, [model; 6])).expect("a feature");
                    let map = Map(made.params as *mut Params);
                    given.iter().take(if rays { 9 } else { 5 }).for_each(|(name, t)| map.resource(name, t.as_raw()));
                    map.resource(c"Output", out.as_raw());
                    for (name, value) in [(c"MV.Scale.X", 1.0), (c"MV.Scale.Y", 1.0), (c"DLSS.Pre.Exposure", 1.0), (c"DLSS.Exposure.Scale", 1.0), (c"FrameTimeDeltaInMsec", 16.0), (c"Jitter.Offset.X", 0.0), (c"Jitter.Offset.Y", 0.0), (c"Sharpness", 0.0)] {
                        map.f32(name, value);
                    }
                    map.u32(c"DLSS.Render.Subrect.Dimensions.Width", render[0]);
                    map.u32(c"DLSS.Render.Subrect.Dimensions.Height", render[1]);
                    map.i32(c"Reset", 1);
                    let mut quickest = Duration::MAX;
                    for _ in 0..20 {
                        let began = Instant::now();
                        gpu.run(|l| {
                            turn(l, &out, Is::Home, Is::Written);
                            // SAFETY: an open list; all that is named lives until it has run.
                            assert!(well(unsafe { (ngx.evaluate)(l.as_raw(), made.handle as *const c_void, map.0, std::ptr::null()) }));
                            turn(l, &out, Is::Written, Is::Home);
                        });
                        quickest = quickest.min(began.elapsed());
                    }
                    let taken = used() - before;
                    println!("{render:?} to {output:?} {} {}: {} MiB, {quickest:.2?}", if rays { "RR" } else { "SR" }, letter(model), taken >> 20);
                    // SAFETY: made by the library for us; the card is through with it.
                    unsafe {
                        (ngx.release)(made.handle as *mut c_void);
                        (ngx.destroy)(made.params as *mut Params);
                    }
                }
            }
        }
    }

    /// How much paint that mirrors sunlight with noisy rays still trembles in what is shown, by the model that made it. (The mask that says where the frame
    /// of now counts changes nothing for any of them, though it does for DLSS's older E and F.)
    #[test]
    #[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
    fn ray_reconstruction_cleans_paint_that_super_resolution_leaves_grainy() {
        use super::super::passes::{texture, turn};
        use super::super::testgpu::{Gpu, committed};
        use windows::Win32::Graphics::Dxgi::Common::*;
        const RENDER: [u32; 2] = [640, 360];
        const OUTPUT: [u32; 2] = [960, 540];
        const FRAMES: u32 = 24;
        let gpu = Gpu::get().expect("a card");
        prepare(&gpu.device, &super::super::nvidia_files::folders()).unwrap();
        let ngx = NGX.get().expect("the driver's part");
        let (w, h) = (RENDER[0] as usize, RENDER[1] as usize);
        // Stripes of 6 and 10, and how each ray of a frame differs from them: by up to 0.6 of it.
        let light = |frame: u32| -> Vec<f32> {
            let mut seed = 0x9e37_79b9u32.wrapping_mul(frame + 1);
            let mut random = || {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                f64::from(seed) / f64::from(u32::MAX)
            };
            (0..w * h).map(|i| (if i % w / 80 % 2 == 0 { 6.0 } else { 10.0 } * (0.4 + 1.2 * random())) as f32).collect()
        };
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16 << 20, D3D12_RESOURCE_FLAG_NONE);
        // Rows of a texture begin at every 256 bytes.
        let fill = |t: &ID3D12Resource, format, bytes: usize, texel: &dyn Fn(usize) -> Vec<u8>| {
            let pitch = (w * bytes).next_multiple_of(256);
            let mut rows = vec![0; pitch * h];
            for i in 0..w * h {
                let at = i / w * pitch + i % w * bytes;
                rows[at..at + bytes].copy_from_slice(&texel(i));
            }
            gpu.write_buffer(&buffer, 0, &rows);
            gpu.copy_rows(t, &buffer, format, RENDER, pitch as u32, true);
        };
        let floats = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
        let of = |size, format| texture(&gpu.device, size, format).unwrap();
        let wide = DXGI_FORMAT_R32G32B32A32_FLOAT;
        let given = [
            (c"Color", wide, None),
            (c"Depth", DXGI_FORMAT_R32_FLOAT, Some(vec![0.02])),
            (c"MotionVectors", DXGI_FORMAT_R16G16_FLOAT, Some(vec![0.0])),
            (c"DLSS.Input.Bias.Current.Color.Mask", DXGI_FORMAT_R8_UNORM, None),
            (c"DLSS.Input.DiffuseAlbedo", wide, Some(vec![0.6, 0.3, 0.4, 1.0])),
            (c"DLSS.Input.SpecularAlbedo", wide, Some(vec![0.3, 0.3, 0.3, 1.0])),
            (c"GBuffer.Normals", wide, Some(vec![0.0, 0.0, 1.0, 0.1])),
            (c"DLSSD.SpecularHitDistance", DXGI_FORMAT_R32_FLOAT, Some(vec![6.0])),
        ]
        .map(|(name, format, value)| {
            let t = of(RENDER, format);
            if let Some(value) = value {
                fill(&t, format, 4 * value.len(), &|_| floats(&value));
            }
            (name, t)
        });
        let mut found = Vec::new();
        for (rays, model) in [(false, PRESET_M), (true, 4), (true, RAYS_E), (true, RAYS_F)] {
            for mask in [0u8, 255] {
                let request = Request::of(HDR | DEPTH_INVERTED | AUTO_EXPOSURE, RENDER, RENDER, OUTPUT, true);
                let made = on_a_list_of_ours(&gpu.device, |list| feature_with(ngx, list.as_raw(), request, rays, Some(model), model, [model; 6])).expect("a feature");
                let out = of(OUTPUT, DXGI_FORMAT_R16G16B16A16_FLOAT);
                let map = Map(made.params as *mut Params);
                given.iter().take(if rays { 8 } else { 4 }).for_each(|(name, t)| map.resource(name, t.as_raw()));
                map.resource(c"Output", out.as_raw());
                for (name, value) in [(c"MV.Scale.X", 1.0), (c"MV.Scale.Y", 1.0), (c"DLSS.Pre.Exposure", 1.0), (c"DLSS.Exposure.Scale", 1.0), (c"FrameTimeDeltaInMsec", 16.0), (c"Sharpness", 0.0)] {
                    map.f32(name, value);
                }
                map.u32(c"DLSS.Render.Subrect.Dimensions.Width", RENDER[0]);
                map.u32(c"DLSS.Render.Subrect.Dimensions.Height", RENDER[1]);
                let mut shown: Vec<Vec<f32>> = Vec::new();
                for frame in 0..FRAMES {
                    let light = light(frame);
                    fill(&given[0].1, wide, 16, &|i| floats(&[light[i], light[i], light[i], 1.0]));
                    fill(&given[3].1, DXGI_FORMAT_R8_UNORM, 1, &|_| vec![mask]);
                    let count = phases(RENDER[0], OUTPUT[0], rays);
                    let place = frame as i32 % count + 1;
                    map.f32(c"Jitter.Offset.X", halton(place, 2) - 0.5);
                    map.f32(c"Jitter.Offset.Y", halton(place, 3) - 0.5);
                    map.i32(c"Reset", i32::from(frame == 0));
                    gpu.run(|l| {
                        turn(l, &out, Is::Home, Is::Written);
                        // SAFETY: an open list; all that is named lives until it has run.
                        assert!(well(unsafe { (ngx.evaluate)(l.as_raw(), made.handle as *const c_void, map.0, std::ptr::null()) }));
                        turn(l, &out, Is::Written, Is::Home);
                    });
                    if frame >= FRAMES - 8 {
                        let pitch = (OUTPUT[0] * 8).next_multiple_of(256);
                        gpu.copy_rows(&out, &buffer, DXGI_FORMAT_R16G16B16A16_FLOAT, OUTPUT, pitch, false);
                        let all = gpu.read_buffer(&buffer, 0, u64::from(pitch * OUTPUT[1]));
                        let half = |b: &[u8]| {
                            let v = u16::from_le_bytes([b[0], b[1]]);
                            (1.0 + f32::from(v & 0x3ff) / 1024.0) * 2f32.powi(i32::from(v >> 10 & 31) - 15)
                        };
                        shown.push((100..440).flat_map(|y| (100..860).map(move |x| (y * pitch + x * 8) as usize)).map(|at| half(&all[at..at + 2])).collect());
                    }
                }
                let n = shown.len() as f32;
                let noise = (0..shown[0].len()).map(|i| {
                    let mean = shown.iter().map(|s| s[i]).sum::<f32>() / n;
                    (shown.iter().map(|s| (s[i] - mean).powi(2)).sum::<f32>() / n).sqrt() / mean
                });
                let noise = 100.0 * noise.sum::<f32>() / shown[0].len() as f32;
                println!("{} {}, mask {mask}: {noise:.2}% from frame to frame", if rays { "RR" } else { "SR" }, letter(model));
                found.push(noise);
                // SAFETY: made by the library for us; the card is through with it.
                unsafe {
                    (ngx.release)(made.handle as *mut c_void);
                    (ngx.destroy)(made.params as *mut Params);
                }
            }
        }
        // (E and F, with none and with all of the mask, against Super Resolution's M.)
        assert!(found[4..].iter().all(|noise| 2.0 * noise < found[0]), "{found:?}");
        assert!(found[6] * 4.0 < found[0], "{found:?}");
    }

    /// A vehicle the camera follows over a road that rushes by, and its shadow: how much of the vehicle stays on the road it left free, and how much
    /// of the sunlight in the shadow that came over it, by the model. On an RTX 4080 with the library of 2026: D 0.3 % and 0.1 %, E 54.8 % and 89.1 %
    /// (the last picture of the vehicle behind it, and squares of light in its shadow), F 2.5 % and none. Marking those places in
    /// `DLSS.DisocclusionMask`, `DLSSD.ResponsivityMask` or the bias mask changed nothing for any of them, so only another model helps.
    #[test]
    #[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
    fn what_a_fast_vehicle_leaves_behind() {
        use super::super::passes::{texture, turn};
        use super::super::testgpu::{Gpu, committed};
        use windows::Win32::Graphics::Dxgi::Common::*;
        const RENDER: [u32; 2] = [640, 360];
        const OUTPUT: [u32; 2] = [960, 540];
        const FRAMES: u32 = 24;
        const SPEED: i32 = 32;
        let gpu = Gpu::get().expect("a card");
        prepare(&gpu.device, &super::super::nvidia_files::folders()).unwrap();
        let ngx = NGX.get().expect("the driver's part");
        let (w, h) = (RENDER[0] as usize, RENDER[1] as usize);
        let buffer = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16 << 20, D3D12_RESOURCE_FLAG_NONE);
        let fill = |t: &ID3D12Resource, format, bytes: usize, texel: &dyn Fn(usize, usize) -> Vec<u8>| {
            let pitch = (w * bytes).next_multiple_of(256);
            let mut rows = vec![0; pitch * h];
            for i in 0..w * h {
                let at = i / w * pitch + i % w * bytes;
                rows[at..at + bytes].copy_from_slice(&texel(i % w, i / w));
            }
            gpu.write_buffer(&buffer, 0, &rows);
            gpu.copy_rows(t, &buffer, format, RENDER, pitch as u32, true);
        };
        let floats = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
        let car = |x: usize, y: usize| (200..330).contains(&x) && (140..230).contains(&y);
        let shade = |x: usize, y: usize| (380..520).contains(&x) && (120..250).contains(&y);
        // (What the road before had there.)
        let freed = |x: usize, y: usize| !car(x, y) && y >= SPEED as usize && car(x, y - SPEED as usize);
        let darkened = |x: usize, y: usize| shade(x, y) && !shade(x, y - SPEED as usize);
        let hash = |mut v: u32| {
            v = (v ^ v >> 16).wrapping_mul(0x7feb_352d);
            v = (v ^ v >> 15).wrapping_mul(0x846c_a68b);
            (v ^ v >> 16) as f32 / u32::MAX as f32
        };
        let road = |x: usize, y: usize, frame: u32| {
            let along = y as i32 - SPEED * frame as i32 + 100_000;
            let coarse = hash(x as u32 / 5 + (along as u32 / 5).wrapping_mul(7919));
            0.25 + 0.2 * coarse
        };
        let of = |size, format| texture(&gpu.device, size, format).unwrap();
        let wide = DXGI_FORMAT_R32G32B32A32_FLOAT;
        let (one, two) = (DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32G32_FLOAT);
        let given = [
            (c"Color", wide), (c"DLSS.Input.DiffuseAlbedo", wide), (c"Depth", one), (c"MotionVectors", two), (c"DLSS.Input.SpecularAlbedo", wide), (c"GBuffer.Normals", wide),
            (c"DLSSD.SpecularHitDistance", one),
        ].map(|(name, format)| (name, of(RENDER, format)));
        fill(&given[2].1, one, 4, &|x, y| floats(&[if car(x, y) { 0.03 } else { 0.02 }]));
        fill(&given[3].1, two, 8, &|x, y| floats(&[0.0, if car(x, y) { 0.0 } else { -SPEED as f32 }]));
        fill(&given[4].1, wide, 16, &|_, _| floats(&[0.04, 0.04, 0.04, 1.0]));
        fill(&given[5].1, wide, 16, &|x, y| floats(&if car(x, y) { [0.0, 0.0, 1.0, 0.5] } else { [0.0, 1.0, 0.0, 0.9] }));
        fill(&given[6].1, one, 4, &|_, _| floats(&[0.0]));
        let albedo = |x, y, frame| if car(x, y) { [0.3, 0.6, 0.3] } else { [road(x, y, frame); 3] };
        let mut found = Vec::new();
        for model in [RAYS_D, RAYS_E, RAYS_F] {
            let request = Request::of(HDR | DEPTH_INVERTED | AUTO_EXPOSURE, RENDER, RENDER, OUTPUT, true);
            let made = on_a_list_of_ours(&gpu.device, |list| feature_with(ngx, list.as_raw(), request, true, Some(model), model, [model; 6])).expect("a feature");
            let out = of(OUTPUT, DXGI_FORMAT_R16G16B16A16_FLOAT);
            let map = Map(made.params as *mut Params);
            given.iter().for_each(|(name, t)| map.resource(name, t.as_raw()));
            map.resource(c"Output", out.as_raw());
            for (name, value) in [(c"MV.Scale.X", 1.0), (c"MV.Scale.Y", 1.0), (c"DLSS.Pre.Exposure", 1.0), (c"DLSS.Exposure.Scale", 1.0), (c"FrameTimeDeltaInMsec", 38.0), (c"Sharpness", 0.0)] {
                map.f32(name, value);
            }
            map.u32(c"DLSS.Render.Subrect.Dimensions.Width", RENDER[0]);
            map.u32(c"DLSS.Render.Subrect.Dimensions.Height", RENDER[1]);
            let (mut ghost, mut light, mut error) = (Vec::new(), Vec::new(), Vec::new());
            for frame in 0..FRAMES {
                fill(&given[1].1, wide, 16, &|x, y| { let [r, g, b] = albedo(x, y, frame); floats(&[r, g, b, 1.0]) });
                fill(&given[0].1, wide, 16, &|x, y| {
                    let sun = if shade(x, y) { 0.25 } else { 1.0 };
                    let noise = 0.8 + 0.4 * hash((x + y * w) as u32 ^ frame.wrapping_mul(0x9e37_79b9));
                    let [r, g, b] = albedo(x, y, frame).map(|c| c * sun * noise);
                    floats(&[r, g, b, 1.0])
                });
                let place = frame as i32 % phases(RENDER[0], OUTPUT[0], true) + 1;
                map.f32(c"Jitter.Offset.X", halton(place, 2) - 0.5);
                map.f32(c"Jitter.Offset.Y", halton(place, 3) - 0.5);
                map.i32(c"Reset", i32::from(frame == 0));
                gpu.run(|l| {
                    turn(l, &out, Is::Home, Is::Written);
                    // SAFETY: an open list; all that is named lives until it has run.
                    assert!(well(unsafe { (ngx.evaluate)(l.as_raw(), made.handle as *const c_void, map.0, std::ptr::null()) }));
                    turn(l, &out, Is::Written, Is::Home);
                });
                if frame < FRAMES - 8 {
                    continue;
                }
                let pitch = (OUTPUT[0] * 8).next_multiple_of(256) as usize;
                gpu.copy_rows(&out, &buffer, DXGI_FORMAT_R16G16B16A16_FLOAT, OUTPUT, pitch as u32, false);
                let all = gpu.read_buffer(&buffer, 0, (pitch * OUTPUT[1] as usize) as u64);
                let half = |at: usize| {
                    let v = u16::from_le_bytes([all[at], all[at + 1]]);
                    if v & 0x7c00 == 0 { return 0.0 }
                    (1.0 + f32::from(v & 0x3ff) / 1024.0) * 2f32.powi(i32::from(v >> 10 & 31) - 15)
                };
                for y in 6..h - 6 {
                    for x in 6..w - 6 {
                        let inside = |of: &dyn Fn(usize, usize) -> bool| of(x - 5, y - 5) && of(x + 5, y + 5) && of(x + 5, y - 5) && of(x - 5, y + 5);
                        let at = (y * 3 / 2) * pitch + (x * 3 / 2) * 8;
                        let (r, g, b) = (half(at), half(at + 2), half(at + 4));
                        if inside(&freed) {
                            // (The road is grey: what is green there is the vehicle's.)
                            ghost.push((g - (r + b) / 2.0) / 0.3);
                        } else if inside(&darkened) {
                            let (lit, dark) = (road(x, y, frame), 0.25 * road(x, y, frame));
                            light.push((g - dark) / (lit - dark));
                        } else if y > 300 {
                            error.push((g - road(x, y, frame)).abs());
                        }
                    }
                }
            }
            let mean = |v: &[f32]| 100.0 * v.iter().sum::<f32>() / v.len() as f32;
            let most = |v: &mut Vec<f32>| { v.sort_by(f32::total_cmp); 100.0 * v[v.len() * 98 / 100] };
            println!("RR {}: of the vehicle {:.1}% (98th {:.1}), of the light {:.1}% (98th {:.1}), road off by {:.1}%", letter(model), mean(&ghost), most(&mut ghost), mean(&light), most(&mut light), mean(&error));
            found.push([mean(&ghost), mean(&light)]);
            // SAFETY: made by the library for us; the card is through with it.
            unsafe {
                (ngx.release)(made.handle as *mut c_void);
                (ngx.destroy)(made.params as *mut Params);
            }
        }
        // Keep D as the low-ghosting reference independent of Auto.
        assert!(found[0].iter().all(|left| left.abs() < 5.0), "{found:?}");
    }

    #[test]
    #[ignore = "needs DLSS and Ray Reconstruction on an NVIDIA card"]
    fn rr_plain_rr_reuses_the_feature_and_returns_the_sharpen_and_copy_targets_home() {
        use super::super::{generate, passes::texture, testgpu::Gpu, textures::Textures};
        use windows::Win32::Graphics::Dxgi::Common::*;
        let gpu = Gpu::get().expect("a card");
        let device = &gpu.device;
        prepare(device, &super::super::nvidia_files::folders()).unwrap();
        let ngx = NGX.get().unwrap();
        let (render, output) = ([2224, 928], [3840, 1600]);
        let request = Request::of(HDR | DEPTH_INVERTED | AUTO_EXPOSURE, render, render, output, true);
        let rr = feature_alone(device, request, true).unwrap();
        let all = Textures::new(device).unwrap();
        let tex = |id, size: [u32; 2], format, flags| all.of(id, &[3, 0, 0, 0, size[0], 0, size[1], 1 | 1 << 16, format, 1, 0, 0, flags, 0]).unwrap();
        let (color, depth, vectors, out) = (tex(1, render, 10, 5), tex(2, render, 40, 2), tex(3, render, 34, 5), tex(4, output, 10, 5));
        let rgba = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let guides = [rgba, rgba, rgba, DXGI_FORMAT_R16_FLOAT].map(|format| texture(device, render, format).unwrap());
        let specular_motion = texture(device, render, DXGI_FORMAT_R16G16_FLOAT).unwrap();
        let map = Map(rr.params as *mut Params);
        for (name, t) in [c"DLSS.Input.DiffuseAlbedo", c"DLSS.Input.SpecularAlbedo", c"GBuffer.Normals", c"DLSSD.SpecularHitDistance"].into_iter().zip(&guides) {
            map.resource(name, t.as_raw());
        }
        let numbers = Numbers { jitter: [0.0; 2], vectors_scale: [1.0; 2], milliseconds: 16.0, before_exposure: 1.0 };
        for (plain, reset) in [(false, true), (false, false), (true, true), (false, true), (false, false)] {
            gpu.run(|list| {
                let prepared = sharpen::between(device, &out, output, true);
                let between = prepared.as_ref().map(|p| &p.texture);
                turn_pair(list, [Some(&out.resource), between], Is::Home, Is::Written);
                let copies = dlss_inputs::clean(device, &Batch::new(list), [(&color, render), (&vectors, render)]);
                let source = copies[0].as_ref().unwrap();
                let target = between.unwrap();
                if plain {
                    turn_batch(list, &[(target, Is::Written, Is::Written)]);
                    assert!(dlss_inputs::large(device, list, (source, rgba), (target, rgba), render, output));
                } else {
                    let picture = Told {
                        color: source, depth: &depth.resource, vectors: copies[1].as_ref().unwrap(), exposure: None,
                        mask: None, out: target, render, numbers: &numbers, reset,
                    };
                    // A reset clears even a previously bound optional motion guide.
                    map.resource(c"GBuffer.SpecularMvec", if reset { std::ptr::null_mut() } else { specular_motion.as_raw() });
                    tell(ngx, list, &rr, &picture).unwrap();
                }
                sharpen::finish(device, list, prepared.as_ref(), &out, true);
                generate::copy_resources(list, &depth.resource, copies[1].as_ref().unwrap(), true).unwrap();
            });
            let complaints = gpu.complaints();
            assert!(complaints.is_empty(), "{complaints:?}");
        }
        // SAFETY: every referencing list has completed.
        unsafe {
            (ngx.release)(rr.handle as *mut c_void);
            (ngx.destroy)(rr.params as *mut Params);
        }
    }

    #[test]
    fn the_engine_s_questions_are_answered() {
        let mut count = 0i32;
        let mut desc = [0u64; 4];
        desc[0] = 0x1_0004;
        desc[2] = 1280 | 2560 << 32;
        desc[3] = &raw mut count as u64;
        assert_eq!((query(std::ptr::null_mut(), desc.as_mut_ptr().cast()), count), (DONE, 32));
        desc[0] = 5;
        assert_eq!(query(std::ptr::null_mut(), desc.as_mut_ptr().cast()), UNKNOWN);
    }

    /// All the engine asks of a context, by its name: how many places there are, one of them, the memory it takes, and what nobody knows.
    fn answers(name: usize) -> (i32, [u32; 2], [u64; 2], u32) {
        let (mut context, mut count, mut place, mut memory) = (name, 0i32, [0f32; 2], [7u64; 2]);
        let (count_at, place_at, memory_at) = (&raw mut count as u64, (&raw mut place).cast::<f32>(), &raw mut memory as u64);
        let mut ask = |words: [u64; 5]| query(&mut context, words.as_ptr().cast_mut().cast());
        assert_eq!(ask([0x1_0004, 0, 1712 | 2560 << 32, count_at, 0]), DONE);
        assert_eq!(ask([0x1_0005, 0, 21 | 18 << 32, place_at as u64, place_at.wrapping_add(1) as u64]), DONE);
        assert_eq!(ask([0x1_0008, 0, memory_at, 0, 0]), DONE);
        let unknown = ask([5, 0, 0, 0, 0]);
        (count, place.map(f32::to_bits), memory, unknown)
    }

    #[test]
    fn a_question_does_not_wait_for_the_picture_that_is_recorded() {
        let name = NEXT.fetch_add(1, Relaxed);
        held(&CONTEXTS).get_or_insert_default().insert(name, Asked::default());
        let wanted = (18, [halton(4, 2) - 0.5, halton(4, 3) - 0.5].map(f32::to_bits), [0; 2], UNKNOWN);
        // While there is another's context, all of them are looked at.
        OTHER_CONTEXTS.fetch_add(1, Release);
        assert!(asks_context());
        assert_eq!(answers(name), wanted);
        OTHER_CONTEXTS.fetch_sub(1, Release);
        std::thread::scope(|s| {
            let (answer, answered) = mpsc::channel();
            // As `evaluate` has it.
            let recorded = held(&CONTEXTS);
            s.spawn(move || answer.send(answers(name)));
            if !asks_context() {
                assert_eq!(answered.recv_timeout(Duration::from_secs(10)), Ok(wanted));
            }
            drop(recorded);
            if asks_context() {
                assert_eq!(answered.recv(), Ok(wanted));
            }
        });
        held(&CONTEXTS).get_or_insert_default().remove(&name);
    }

    /// How long the engine waits for an answer while a picture is recorded. Run it with LARP_PC_DLSS_CPU_FAST=0 and without.
    #[test]
    #[ignore = "manual CPU microbenchmark, needs a card and a driver that have it, and NVIDIA's files"]
    fn a_question_beside_a_recorded_picture() {
        use super::super::passes::{texture, turn};
        use super::super::testgpu::Gpu;
        use windows::Win32::Graphics::Dxgi::Common::*;
        let gpu = Gpu::get().expect("a card");
        prepare(&gpu.device, &super::super::nvidia_files::folders()).unwrap();
        let ngx = NGX.get().expect("the driver's part");
        let (render, output) = ([1712, 960], [2560, 1440]);
        let f = feature_alone(&gpu.device, Request::of(HDR | DEPTH_INVERTED | AUTO_EXPOSURE, render, render, output, true), false).unwrap();
        let of = |size, format| texture(&gpu.device, size, format).unwrap();
        let wide = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let (color, out) = (of(render, wide), of(output, wide));
        let (depth, vectors) = (of(render, DXGI_FORMAT_R32_FLOAT), of(render, DXGI_FORMAT_R16G16_FLOAT));
        let numbers = Numbers { jitter: [0.0; 2], vectors_scale: [1.0; 2], milliseconds: 16.0, before_exposure: 1.0 };
        let name = NEXT.fetch_add(1, Relaxed);
        held(&CONTEXTS).get_or_insert_default().insert(name, Asked::default());
        let (mut recorded, mut waited) = (Vec::new(), Vec::new());
        std::thread::scope(|s| {
            let ((begin, begun), (answer, answered)) = (mpsc::channel::<()>(), mpsc::channel());
            s.spawn(move || {
                for () in begun {
                    let at = Instant::now();
                    answers(name);
                    answer.send(at.elapsed()).unwrap();
                }
            });
            for n in 0..500 {
                gpu.run(|list| {
                    turn(list, &out, Is::Home, Is::Written);
                    let told = Told { color: &color, depth: &depth, vectors: &vectors, exposure: None, mask: None, out: &out, render, numbers: &numbers, reset: n == 0 };
                    let all = held(&CONTEXTS);
                    let at = Instant::now();
                    begin.send(()).unwrap();
                    tell(ngx, list, &f, &told).unwrap();
                    recorded.push(at.elapsed());
                    drop(all);
                    turn(list, &out, Is::Written, Is::Home);
                });
                waited.push(answered.recv().unwrap());
            }
        });
        held(&CONTEXTS).get_or_insert_default().remove(&name);
        for (what, all) in [("the library records for", &mut recorded), ("four questions meanwhile take", &mut waited)] {
            all.sort();
            println!("{what} {:?} (median), {:?} (one in ten is longer)", all[all.len() / 2], all[all.len() * 9 / 10]);
        }
        // SAFETY: made by the library for us; the card is through with it.
        unsafe {
            (ngx.release)(f.handle as *mut c_void);
            (ngx.destroy)(f.params as *mut Params);
        }
    }
}
