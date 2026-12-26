//! NVIDIA's DLSS in the place of the engine's upscaler, and the engine's calls to it, which go on to AMD's FSR if that is to do it ([`super::fsr`]).
//!
//! The engine can hand its picture to an upscaler that is not its own ([`super::upscaler`]: which, and how large the engine draws for it). It then
//! calls four functions of a library of AMD's (their descriptions are public: `ffx_api.h`, `ffx_upscale.h`). Those four are here and are answered by
//! DLSS, which is recorded in a list of ours where the engine's call stands ([`Recorder::aside`]). The library with NVIDIA's part of it comes with the
//! driver and is called through its exports (`nvsdk_ngx.h`); nothing of it is in this program. From Darner's `dlss.rs` (GPL-3.0-or-later).
use std::collections::HashMap;
use std::ffi::{CStr, c_void};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use super::dlss_inputs::{self, Masks, Numbers, says};
use super::{fsr, xess};
use super::overlap;
use super::passes::{Is, turn};
use super::recorder::Recorder;
use super::raw;
use super::raw_shadows;
use super::rr;
use super::sharpen;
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
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    // SAFETY: texts with an end; the driver's own library.
    let found = cores().into_iter().find_map(|path| {
        let library = unsafe { LoadLibraryExW(wide(&path).as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        (!library.is_null()).then_some((library, path))
    });
    let (library, path) = found.ok_or("the driver has no part for it")?;
    let export = |name: &CStr| {
        // SAFETY: a library that stays, a text with an end.
        unsafe { GetProcAddress(library, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("the driver's part has no {}", name.to_string_lossy()))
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
    super::generate::offered(generates);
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
    /// What the library was told for a part of the output's size ([`quality`]).
    quality: i32,
}

/// Those of others, which do it in DLSS's place.
enum Other {
    Fsr(fsr::Context),
    Xess(xess::Context),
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
    ahead: Arc<Mutex<Ahead>>,
    /// AMD's or Intel's, if that is who does it.
    other: Option<Other>,
    refused: Option<([u32; 2], [u32; 2], Option<u32>)>,
    /// The last picture of Ray Reconstruction's.
    rebuilt: Option<Rebuilt>,
    /// Which made the picture before this one (that with the rays: `true`); none: there is nothing before the next.
    last: Option<bool>,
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
        *SAID.get_or_init(|| std::env::var("LARP_RR_HOLD_FRAMES").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(8).min(60))
    }
}

static CONTEXTS: Mutex<Option<HashMap<usize, Asked>>> = Mutex::new(None);
/// Features nobody records with any more, which lists on their way may still use.
static LEFT: Mutex<Vec<(Instant, usize, usize)>> = Mutex::new(Vec::new());
/// The same of others' contexts.
static LEFT_OTHERS: Mutex<Vec<(Instant, Other)>> = Mutex::new(Vec::new());
static NEXT: AtomicUsize = AtomicUsize::new(1);
static MADE: AtomicU64 = AtomicU64::new(0);

pub(super) fn held<T>(lock: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

/// The card is through with everything recorded so long ago.
pub(super) const GONE: Duration = Duration::from_secs(5);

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

/// Lets go of features left long ago. The library is ours meanwhile.
fn sweep(ngx: &Ngx) {
    held(&LEFT).retain(|&(since, handle, params)| {
        let stays = since.elapsed() < GONE;
        if !stays {
            // SAFETY: made by the library for us; the card is long through with what used them.
            unsafe {
                (ngx.release)(handle as *mut c_void);
                (ngx.destroy)(params as *mut Params);
            }
        }
        stays
    });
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
        let mut asked = Asked { flags: field(desc, 0x10), most: [field(desc, 0x14), field(desc, 0x18)], ..Asked::default() };
        // (The engine begins anew with every reset, which is when another upscaler counts.)
        let who = upscaler::who();
        if matches!(who, Who::Fsr | Who::Xess) {
            held(&LEFT_OTHERS).retain(|(since, _)| since.elapsed() < GONE);
            let device = super::card::get().map(|card| card.device.clone()).ok_or("there is no card".to_owned());
            let made = device.and_then(|device| match who {
                Who::Fsr => fsr::Context::new(&device, desc).map(Other::Fsr),
                _ => xess::Context::new(&device, asked.flags, asked.most, [field(desc, 0x1C), field(desc, 0x20)]).map(Other::Xess),
            });
            match made {
                Ok(context) => asked.other = Some(context),
                Err(why) => tracing::warn!("{}: not made: {why}{}", if who == Who::Fsr { "FSR" } else { "XeSS" }, if there() { "; DLSS does it" } else { "" }),
            }
        }
        tracing::info!("upscaler: the engine begins with it: at most {:?}, to {:?}, marks {:#x}", asked.most, [field::<u32>(desc, 0x1C), field::<u32>(desc, 0x20)], asked.flags);
        if asked.other.is_none() && there() {
            make_ahead(&asked, [field(desc, 0x1C), field(desc, 0x20)]);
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
            leave(asked.feature);
            leave(asked.rays);
            held(&LEFT_OTHERS).extend(asked.other.map(|context| (Instant::now(), context)));
        }
        None => return WRONG,
    }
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

/// How many such places there are for a width drawn and a width shown.
fn phases(render: u32, output: u32) -> i32 {
    (8 * u128::from(output).pow(2)).div_ceil(u128::from(render.max(1)).pow(2)).min(i32::MAX as u128) as i32
}

extern "system" fn query(context: *mut usize, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return WRONG;
    }
    let desc = desc.cast_const();
    if !context.is_null() {
        // SAFETY: the engine's place for what `create` gave it.
        let name = unsafe { context.read() };
        let mut all = held(&CONTEXTS);
        // SAFETY: a description of the engine's.
        let said = all.as_mut().and_then(|all| unsafe { match all.get_mut(&name)?.other.as_mut()? { Other::Fsr(context) => context.query(desc), Other::Xess(_) => None } });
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
                out.write(phases(field(desc, 0x10), field(desc, 0x14)));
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
const RAYS_E: u32 = 5;
const RAYS_F: u32 = 6;
/// The whole u32 range is a valid explicit request. Keep Auto outside it.
static MODEL: AtomicU64 = AtomicU64::new(u64::MAX);

fn asked_model() -> Option<u32> {
    MODEL.load(Relaxed).try_into().ok()
}

static LAST_MODEL: AtomicU32 = AtomicU32::new(0);

/// The preset of the last successful evaluation, SR or Ray Reconstruction.
pub(super) fn model_letter() -> Option<String> {
    let model = LAST_MODEL.load(Relaxed);
    (1..=26).contains(&model).then(|| char::from(b'A' + model as u8 - 1).to_string())
}

/// The model the player wants, by the library's number.
pub(crate) fn ask_model(model: Option<u32>) {
    MODEL.store(model.map_or(u64::MAX, u64::from), Relaxed);
}

/// Whether a card of this name reckons model M without numbers of eight bits: RTX 20 and 30, and the workstation cards of their time.
fn is_older(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let has = |part: &str| name.contains(part);
    let newer = name.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "ADA") || has("L40") || has("BLACKWELL") || !has("QUADRO") && (has("RTX 40") || has("RTX 50"));
    !newer && ["RTX 30", "RTX 20", "RTX A", "QUADRO RTX", "TITAN RTX"].into_iter().any(has)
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

/// Ray Reconstruction's model for a mode ([`quality`]'s number). Nothing chosen (0): E from Balanced up, F below that. F keeps hair, skin and signs
/// sharper while the camera turns, but trembles more in the dark. A driver before 580.00 has no F.
fn rays_model(asked: u32, performance: bool, has_f: bool) -> u32 {
    match asked {
        0 if performance && has_f => RAYS_F,
        0 => RAYS_E,
        RAYS_F if !has_f => RAYS_E,
        asked => asked,
    }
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
            tracing::warn!("Ray Reconstruction: driver {}.{:02} has no model F (580.00 has): model E stands in for it", v / 100, v % 100);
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
    let performance = matches!(request.quality, 0 | 3);
    if rays {
        let asked = rr::model();
        let model = |performance| rays_model(asked, performance, has_f());
        // (In the order of their numbers: performance, balanced, quality, ultra performance, ultra quality, full size.)
        return feature_with(ngx, list, request, true, Some(asked), model(performance), [true, false, false, true, false, false].map(model));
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

fn feature_with(ngx: &Ngx, list: *mut c_void, request: Request, rays: bool, asked: Option<u32>, model: u32, models: [u32; 6]) -> Result<Feature, String> {
    let Request { flags, render, output, quality, auto_exposure } = request;
    let mut params = std::ptr::null_mut();
    // SAFETY: a place for the answer.
    let said = unsafe { (ngx.allocate)(&mut params) };
    if !well(said) || params.is_null() {
        return Err(format!("no parameters ({said:#x})"));
    }
    let map = Map(params);
    let marks = [(flags & HDR != 0, 1), (flags & VECTORS_AT_OUTPUT == 0, 2), (flags & VECTORS_JITTERED != 0, 4), (flags & DEPTH_INVERTED != 0, 8), (auto_exposure, 64)];
    for (name, value) in [(c"CreationNodeMask", 1), (c"VisibilityNodeMask", 1), (c"Width", render[0]), (c"Height", render[1]), (c"OutWidth", output[0]), (c"OutHeight", output[1])] {
        map.u32(name, value);
    }
    map.i32(c"PerfQualityValue", quality);
    map.i32(c"DLSS.Feature.Create.Flags", marks.iter().map(|&(on, bit)| if on { bit } else { 0 }).sum());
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
    Ok(Feature { handle: handle as usize, params: params as usize, render, output, auto_exposure, model: asked, accepted: model, quality })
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
/// Whom Windows gives as much of the card's memory keeps DLSS's own feature beside Ray Reconstruction's.
const KEEPS_BOTH: u64 = 10 << 30;

/// `LARP_DLSS_KEEP_SR`: whether DLSS's own feature stays while Ray Reconstruction makes the pictures; not said: by the card's memory, and until that is
/// short.
fn keeps_both() -> bool {
    static SAID: OnceLock<Option<bool>> = OnceLock::new();
    let said = *SAID.get_or_init(|| match std::env::var("LARP_DLSS_KEEP_SR").ok()?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    });
    said.unwrap_or_else(|| super::card::memory_used().is_some_and(|[_, room]| room >= KEEPS_BOTH) && !super::card::short())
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
        if !gone() && if rays { made.rays.is_some() && says("LARP_RR_PREWARM_SR") && keeps_both() && free() >= ROOM_FOR_BOTH } else { free() >= ROOM } {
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
        // (A device that is gone says it is through with everything.)
        while fence.GetCompletedValue() < 1 {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(made)
    }
}

/// `LARP_RR_BRIEF_MISS`: so many pictures in a row are only made large, evenly, when Ray Reconstruction's surfaces are missing and DLSS's own feature
/// is not there: the first after the pause menu or a cut has none yet, and the next one has. To make that feature for them held the game for a third of
/// a second. `LARP_RR_MENU_PLAIN`: and so are those of a menu or a loading screen, behind which the engine draws no surfaces.
fn plain_ones() -> (u32, bool) {
    static SAID: OnceLock<(u32, bool)> = OnceLock::new();
    *SAID.get_or_init(|| {
        let brief = std::env::var("LARP_RR_BRIEF_MISS").ok().and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(3).min(60);
        (brief, says("LARP_RR_MENU_PLAIN"))
    })
}
/// Surfaces that were last drawn longer ago than this are no menu's.
const A_MENU: u64 = 3600;
/// Ray Reconstruction's feature goes when nobody has wanted it for so many pictures.
const UNWANTED: u32 = 300;
/// Shorter debounce when card memory is short, avoiding instant teardown on transient flips.
const UNWANTED_SHORT: u32 = 30;

fn should_release_rr(unwanted: u32, short: bool) -> bool {
    let unwanted_limit = if short { UNWANTED_SHORT } else { UNWANTED };
    unwanted >= unwanted_limit
}

/// What Ray Reconstruction wants to know of the surfaces, out of the engine's textures.
fn rays_guides(
    renderer: &super::recorder::Renderer,
    list: &ID3D12GraphicsCommandList7,
    found: &rr::Found,
    (color, masks, planes, inverted): (&Arc<super::textures::Tex>, &[Option<Arc<super::textures::Tex>>; 2], [f32; 2], bool),
    render: [u32; 2],
    jitter: [f32; 2],
) -> Result<rr::Guides, String> {
    let beside = rr::Beside { color, masks: masks.each_ref().map(Option::as_ref), planes, inverted };
    let guides = rr::guides(&renderer.device, list, found, render, &beside)?;
    let depth = found.depth.view_format(0, false, 0).map(|f| (&found.depth.resource, DXGI_FORMAT(f as i32)));
    if let Some(depth) = depth {
        let [.., facing, far] = guides.seen();
        raw::distance(&renderer.device, list, facing, (depth, found.depth.id), far, (found.view.as_ref(), jitter), render, renderer.space.frames())?;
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
    map.resource(c"ExposureTexture", or_none(told.exposure));
    map.resource(c"DLSS.Input.Bias.Current.Color.Mask", or_none(told.mask));
    let numbers = told.numbers;
    for (name, value) in [
        (c"Jitter.Offset.X", numbers.jitter[0]),
        (c"Jitter.Offset.Y", numbers.jitter[1]),
        (c"MV.Scale.X", numbers.vectors_scale[0]),
        (c"MV.Scale.Y", numbers.vectors_scale[1]),
        (c"Sharpness", 0.0),
        (c"DLSS.Pre.Exposure", numbers.before_exposure),
        (c"DLSS.Exposure.Scale", 1.0),
        (c"FrameTimeDeltaInMsec", numbers.milliseconds),
    ] {
        map.f32(name, value);
    }
    map.i32(c"Reset", i32::from(told.reset));
    map.u32(c"DLSS.Render.Subrect.Dimensions.Width", told.render[0]);
    map.u32(c"DLSS.Render.Subrect.Dimensions.Height", told.render[1]);
    // SAFETY: an open list of ours; the feature and the textures stay for as long as the card needs them.
    let said = unsafe { (ngx.evaluate)(list.as_raw(), f.handle as *const c_void, map.0, std::ptr::null()) };
    if !well(said) {
        return Err(format!("the library refuses a picture ({said:#x})"));
    }
    LAST_MODEL.store(f.accepted, Relaxed);
    Ok(())
}

/// What Ray Reconstruction is told on top of that.
fn tell_guides(f: &Feature, found: &rr::Found, guides: &rr::Guides, evaluate: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let map = Map(f.params as *mut Params);
    let names = [c"DLSS.Input.DiffuseAlbedo", c"DLSS.Input.SpecularAlbedo", c"GBuffer.Normals", c"DLSSD.SpecularHitDistance"];
    names.iter().zip(&guides.surfaces).for_each(|(name, guide)| map.resource(name, guide.as_raw()));
    map.resource(c"GBuffer.Roughness", std::ptr::null_mut());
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
    let mut done = Err("no list of the engine's was found for it".to_owned());
    super::hooks::recording(token, |r| {
        // SAFETY: this thread records into the context; the description is there for the call.
        done = unsafe { evaluate(r, name, desc) };
    });
    match done {
        Ok(()) => DONE,
        Err(why) => {
            once(&why);
            FAILED
        }
    }
}

/// # Safety
/// The recorder's context is this thread's, and `desc` is the engine's description of a picture.
unsafe fn evaluate(r: &mut Recorder, name: usize, desc: *const u8) -> Result<(), String> {
    let renderer = r.renderer();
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
    let numbers = Numbers {
        jitter: [number(0x168), number(0x16C)],
        vectors_scale: [number(0x170), number(0x174)],
        milliseconds: number(0x190),
        before_exposure: number(0x194),
    }
    .sound();
    let jitter = numbers.jitter;
    // SAFETY: as above.
    let reset = unsafe { field::<u8>(desc, 0x198) } != 0;
    let mut all = held(&CONTEXTS);
    let asked = all.as_mut().and_then(|all| all.get_mut(&name)).ok_or("the engine did not begin with it")?;
    // (Nought where the engine has no such mask.)
    let policy = Masks::now().wants();
    let wants = |i: usize| asked.other.is_some() || policy[i];
    let mut masks = [(0, 0xD8), (1, 0x108)].map(|(i, offset)| if wants(i) { renderer.textures.get(at(offset)) } else { None });
    if asked.other.is_none() && masks[1].as_ref().is_some_and(|b| masks[0].as_ref().is_some_and(|a| a.id == b.id) || dlss_inputs::mask_format(b, render).is_none()) {
        masks[1] = None;
    }
    let auto_exposure = asked.flags & AUTO_EXPOSURE != 0 || exposure.is_none();
    let request = Request::of(asked.flags, asked.most, render, output, auto_exposure);
    let fits = |f: &Feature, model: Option<u32>| {
        f.model == model && f.output == output && f.quality == request.quality && render[0] <= f.render[0] && render[1] <= f.render[1] && (f.auto_exposure || !auto_exposure)
    };
    // (Those made ahead: whoever makes them is waited for only if there is nothing else.)
    if asked.other.is_none() {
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
    if should_release_rr(asked.unwanted, super::card::short()) || !asked.rays.as_ref().is_some_and(|f| fits(f, Some(rr::model()))) {
        if asked.rays.is_some() && !rr::on() {
            rr::forget_guides();
        }
        leave(asked.rays.take());
        asked.last = asked.last.filter(|rays| !*rays);
    }
    let refused = asked.feature.is_none() && asked.refused == Some((render, output, asked_model()));
    let (hdr, vectors_at_output) = (asked.flags & HDR != 0, asked.flags & VECTORS_AT_OUTPUT != 0);
    let looked = (rr::on() && asked.other.is_none()).then(|| rr::find(&renderer, &rr::Wanted { render, jitter, depth: &depth, vectors: &vectors, hdr, vectors_at_output }));
    if refused && !matches!(looked, Some(Ok(_))) {
        return Err("it was refused for this size and model".into());
    }
    let (found, plainly) = match looked {
        Some(Ok(found)) => {
            asked.missed = 0;
            (Some(found), false)
        }
        // (Nothing was made without it so far: it is DLSS's turn, and its feature stays then.)
        Some(Err(missing)) => {
            asked.missed = asked.missed.saturating_add(1);
            let alone = asked.rays.is_some() && asked.feature.is_none() && asked.steady > 0;
            if alone && !reset && asked.rebuilt.is_some_and(|last| last.stays(Rebuilt::most(), asked.missed, out.id, super::frames::now())) {
                static HELD: AtomicU64 = AtomicU64::new(0);
                if HELD.fetch_add(1, Relaxed) < 5 {
                    tracing::info!("Ray Reconstruction: its last picture stays for one more ({})", missing.why());
                }
                // (What it makes next begins anew.)
                asked.last = None;
                return Ok(());
            }
            let (brief, menus) = plain_ones();
            let menu = menus && !reset && missing.since.is_some_and(|since| since <= A_MENU);
            (None, alone && (asked.missed <= brief || menu))
        }
        None => (None, false),
    };
    let used: Vec<_> = [&color, &depth, &vectors, &out].into_iter().chain(&exposure).chain(masks.iter().flatten()).chain(found.iter().flat_map(|f| f.textures())).cloned().collect();
    let planes = [number(0x19C), number(0x1A0)];
    let mut done = Err("no list to be had".to_owned());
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
    let area = if vectors_at_output { output } else { render };
    // Ray Reconstruction as it goes on from picture to picture, beside the engine's next frame ([`overlap`]).
    let goes_on = asked.other.is_none() && asked.last == Some(true) && asked.steady >= STEADY && !reset && !raw::begins();
    let beside = found.as_ref().filter(|_| goes_on && r.may_end_beside()).zip(asked.rays.as_ref()).zip(NGX.get());
    overlap::lives(beside.is_some());
    if let Some(((found, f), ngx)) = beside {
        let known = overlap::known();
        let twins = known.all();
        let mut used = used.clone();
        used.extend(twins.iter().map(|t| t.0.clone()));
        used.sort_by_key(|t| t.id);
        used.dedup_by_key(|t| t.id);
        // First what goes by textures the next frame draws anew, on the engine's queue.
        let mut made = Err("no list to be had".to_owned());
        let mut depth_copy = None;
        // SAFETY: the caller's.
        unsafe {
            r.aside(&used, |list| {
                let _one = held(&ONE);
                sweep(ngx);
                let clean = dlss_inputs::clean(&renderer.device, list, [(&color, render), (&vectors, area)]);
                made = rays_guides(&renderer, list, found, (&color, &masks, planes, asked.flags & DEPTH_INVERTED != 0), render, jitter).map(|guides| (clean, guides));
                inputs = super::generate::copied(list, &depth, &vectors, said);
                neural = super::neural::copied(list, &depth, &vectors, said, inputs.as_ref().map(|i| &i.copies));
                // (Pictures between the frames are made of a copy of the depth too: one does for both.)
                depth_copy = inputs.as_ref().map(|i| &i.copies).or(neural.as_ref().map(|i| &i.copies)).filter(|_| known.is_for_rays(depth.id) && !super::sides::before("depth")).map(|c| c.depth.clone());
                let needed = twins.iter().filter(|(tex, _)| tex.id != depth.id || depth_copy.is_none());
                needed.for_each(|(tex, twin)| overlap::copy(list, &known, tex, &twin.twin));
            });
        }
        if let Some(inputs) = inputs.take() {
            super::generate::recorded(r.last(), inputs);
        }
        if let Some(inputs) = neural.take() {
            super::neural::recorded(r.last(), inputs);
        }
        let made = made.and_then(|(clean, guides)| {
            // (Of the engine's own textures it reads copies too, once it was seen that the next frame waited for one.)
            let mut reads = Vec::new();
            let mut seen = |tex: &Arc<super::textures::Tex>, ours: Option<&ID3D12Resource>| {
                let copy = ours.or_else(|| known.twin(tex.id, overlap::RAYS).filter(|t| !t.late).map(|t| &t.twin)).cloned();
                copy.unwrap_or_else(|| {
                    reads.push(tex.id);
                    tex.resource.clone()
                })
            };
            let (color, depth, vectors) = (seen(&color, clean[0].as_ref()), seen(&depth, depth_copy.as_ref()), seen(&vectors, clean[1].as_ref()));
            let exposure = exposure.as_ref().map(|t| seen(t, None));
            let mut done = Err("no list to be had".to_owned());
            let record = |list: &ID3D12GraphicsCommandList7| {
                let _one = held(&ONE);
                let between = sharpen::between(&renderer.device, &out, output);
                turn(list, &out.resource, Is::Home, Is::Written);
                if let Some(between) = &between {
                    turn(list, between, Is::Home, Is::Written);
                }
                let told = Told {
                    color: &color,
                    depth: &depth,
                    vectors: &vectors,
                    exposure: exposure.as_ref(),
                    mask: guides.mask.as_ref(),
                    out: between.as_ref().unwrap_or(&out.resource),
                    render,
                    numbers: &numbers,
                    reset: false,
                };
                done = tell_guides(f, found, &guides, || tell(ngx, list, f, &told));
                match &between {
                    Some(between) if done.is_ok() => sharpen::record(&renderer.device, list, between, &out, output, hdr),
                    Some(between) => turn(list, between, Is::Written, Is::Home),
                    None => {}
                }
                turn(list, &out.resource, Is::Written, Is::Home);
            };
            // SAFETY: the caller's.
            unsafe { r.alone(&reads, &[out.id], twins.into_iter().map(|t| t.1).collect(), record) };
            done
        });
        match made {
            Ok(()) => {
                rr::made();
                raw::made(true);
                raw_shadows::took(true, renderer.space.frames());
                asked.steady += 1;
                if asked.steady.is_multiple_of(300) && !keeps_both() {
                    leave(asked.feature.take());
                }
                return Ok(());
            }
            Err(why) => once(&format!("beside the next frame: {why}")),
        }
    }
    let record = |list: &ID3D12GraphicsCommandList7| {
        if let Some(context) = &mut asked.other {
            let textures = [Some(&color), Some(&depth), Some(&vectors), exposure.as_ref(), masks[0].as_ref(), masks[1].as_ref()];
            let mut read: Vec<_> = textures.into_iter().flatten().collect();
            read.sort_by_key(|t| t.id);
            read.dedup_by_key(|t| t.id);
            let clean = if dlss_inputs::cleans_for_others() { dlss_inputs::clean(&renderer.device, list, [(&color, render), (&vectors, area)]) } else { [None, None] };
            // (AMD's library turns them itself.)
            let ours = matches!(context, Other::Xess(_));
            if ours {
                read.iter().map(|t| &t.resource).chain(clean.iter().flatten()).for_each(|t| turn(list, t, Is::Home, Is::Read));
                turn(list, &out.resource, Is::Home, Is::Written);
            }
            let [a, b, c, d, e, f] = textures.map(|t| t.map(|t| &t.resource));
            let (a, c) = (clean[0].as_ref().or(a), clean[1].as_ref().or(c));
            // SAFETY: the engine's description; an open list of ours, which keeps the textures.
            done = unsafe {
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
                }
            };
            if ours {
                read.iter().map(|t| &t.resource).chain(clean.iter().flatten()).for_each(|t| turn(list, t, Is::Read, Is::Home));
                turn(list, &out.resource, Is::Written, Is::Home);
            }
            if done.is_ok() {
                inputs = super::generate::copied(list, &depth, &vectors, said);
            }
            neural = super::neural::copied(list, &depth, &vectors, said, inputs.as_ref().map(|i| &i.copies));
            return;
        }
        let Some(ngx) = NGX.get() else {
            done = Err("neither FSR nor DLSS is there".into());
            return;
        };
        turn(list, &out.resource, Is::Home, Is::Written);
        let _one = held(&ONE);
        sweep(ngx);
        // (To be sharpened, the picture goes into a texture of ours first.)
        let between = sharpen::between(&renderer.device, &out, output);
        if let Some(between) = &between {
            turn(list, between, Is::Home, Is::Written);
        }
        let clean = if plainly { [None, None] } else { dlss_inputs::clean(&renderer.device, list, [(&color, render), (&vectors, area)]) };
        // What both of its kinds are told; the answer of the library.
        let make = |f: &Feature, fresh: bool, mask: Option<&ID3D12Resource>| {
            let told = Told {
                color: clean[0].as_ref().unwrap_or(&color.resource),
                depth: &depth.resource,
                vectors: clean[1].as_ref().unwrap_or(&vectors.resource),
                exposure: exposure.as_ref().map(|t| &t.resource),
                mask,
                out: between.as_ref().unwrap_or(&out.resource),
                render,
                numbers: &numbers,
                reset: reset || fresh,
            };
            tell(ngx, list, f, &told)
        };
        done = (|| {
            if let Some(found) = &found {
                let made = (|| {
                    let guides = rays_guides(&renderer, list, found, (&color, &masks, planes, asked.flags & DEPTH_INVERTED != 0), render, jitter)?;
                    if asked.rays.is_none() {
                        asked.rays = Some(feature(ngx, list.as_raw(), request, true)?);
                    }
                    let f = asked.rays.as_ref().ok_or("it is not made")?;
                    tell_guides(f, found, &guides, || make(f, asked.last != Some(true) || raw::begins(), guides.mask.as_ref()))
                })();
                match made {
                    Ok(()) => {
                        rr::made();
                        raw::made(true);
                        raw_shadows::took(true, renderer.space.frames());
                        asked.last = Some(true);
                        asked.rebuilt = Some(Rebuilt { texture: out.id, shown: super::frames::now() });
                        asked.steady += 1;
                        // (It has done all of them for a while: the other gives its memory back, where there is not enough for both.)
                        if asked.steady.is_multiple_of(300) && !keeps_both() {
                            leave(asked.feature.take());
                        }
                        return Ok(());
                    }
                    Err(why) => rr::refused(&why),
                }
            }
            if plainly {
                let (to, format) = (between.as_ref().unwrap_or(&out.resource), super::passes::plain(DXGI_FORMAT(out.format as i32)));
                if dlss_inputs::large(&renderer.device, list, &color, (to, format), render, output) {
                    // (What comes next begins anew.)
                    asked.last = None;
                    return Ok(());
                }
            }
            asked.steady = 0;
            raw::made(false);
            raw_shadows::took(false, 0);
            if refused {
                return Err("it was refused for this size and model".into());
            }
            if asked.feature.is_none() {
                match feature(ngx, list.as_raw(), request, false) {
                    Ok(f) => asked.feature = Some(f),
                    Err(why) => {
                        asked.refused = Some((render, output, asked_model()));
                        return Err(why);
                    }
                }
            }
            let made = match &masks[1] {
                Some(through) => dlss_inputs::mask(&renderer.device, list, masks[0].as_ref(), through, render),
                None => None,
            };
            let mask = made.as_ref().or(masks[0].as_ref().map(|m| &m.resource));
            let done = make(asked.feature.as_ref().ok_or("it is not made")?, asked.last != Some(false), mask);
            asked.last = done.is_ok().then_some(false);
            done
        })();
        match &between {
            Some(between) if done.is_ok() => sharpen::record(&renderer.device, list, between, &out, output, hdr),
            Some(between) => turn(list, between, Is::Written, Is::Home),
            None => {}
        }
        turn(list, &out.resource, Is::Written, Is::Home);
        if done.is_ok() {
            inputs = super::generate::copied(list, &depth, &vectors, said);
        }
        neural = super::neural::copied(list, &depth, &vectors, said, inputs.as_ref().map(|i| &i.copies));
    };
    // SAFETY: the caller's.
    unsafe { r.aside(&used, record) };
    if let Some(inputs) = inputs {
        super::generate::recorded(r.last(), inputs);
    }
    if let Some(inputs) = neural {
        super::neural::recorded(r.last(), inputs);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!([phases(2560, 2560), phases(1280, 2560), phases(1707, 2560)], [8, 32, 18]);
        let all: Vec<[f32; 2]> = (1..=8).map(|i| [halton(i, 2) - 0.5, halton(i, 3) - 0.5]).collect();
        assert!(all.iter().flatten().all(|v| (-0.5..0.5).contains(v)));
        assert_eq!(all[0][0], 0.0);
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
        let asked = |model| [(false, true), (true, true), (true, false)].map(|(performance, has_f)| rays_model(model, performance, has_f));
        assert_eq!([asked(0), asked(RAYS_F), asked(4)], [[5, 6, 5], [6, 6, 5], [4, 4, 4]]);
    }

    /// Both kinds for every mode, one behind the other, from where a player's files would be found; and a picture by each.
    #[test]
    #[ignore = "needs a card and a driver that have it, and NVIDIA's files"]
    fn the_library_makes_a_picture_in_every_mode() {
        use super::super::passes::texture;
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
                // SAFETY: made by the library for us; the card is through with it.
                unsafe {
                    (ngx.release)(made.handle as *mut c_void);
                    (ngx.destroy)(made.params as *mut Params);
                }
            }
        }
    }

    #[test]
    fn rr_release_debounces_under_short_memory() {
        assert!(!should_release_rr(1, true));
        assert!(!should_release_rr(UNWANTED_SHORT - 1, true));
        assert!(should_release_rr(UNWANTED_SHORT, true));
        assert!(!should_release_rr(UNWANTED_SHORT, false));
        assert!(!should_release_rr(UNWANTED - 1, false));
        assert!(should_release_rr(UNWANTED, false));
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
}
