//! AMD's FSR in the place of the engine's upscaler: the engine's calls ([`super::dlss`]) passed on to AMD's library for the PC, whose descriptions
//! are the same (`ffx_api.h`, `ffx_upscale.h`), with the console's device, list and textures replaced by ours.
//!
//! The library is loaded from a folder and called through its exports; nothing of it is in this program. It records with the older kind of barriers
//! and wants what it reads and writes as compute programs do: so every texture leaves home for the layout those barriers know for that, and comes
//! back behind it. From Darner's `ffx.rs` and `fsr.rs` (GPL-3.0-or-later).
use std::ffi::{CStr, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::fsrfg::This;

const LIBRARY: &str = "amd_fidelityfx_loader_dx12.dll";
const UPSCALER: &str = "amd_fidelityfx_upscaler_dx12.dll";
const GENERATOR: &str = "amd_fidelityfx_framegeneration_dx12.dll";

static OWN: AtomicBool = AtomicBool::new(false);

/// The player wants an upscaler of their own in the place of AMD's. Counts at the start.
pub(crate) fn ask_own(on: bool) {
    OWN.store(on, Relaxed);
}

/// FSR 3.1 is to upscale, not the version the library picks (FSR 4 where the card has it).
static THREE: AtomicBool = AtomicBool::new(false);

/// Counts from the engine's next reset ([`super::upscaler`]). Frame generation keeps its own choice.
pub(crate) fn ask_3_1(on: bool) {
    THREE.store(on, Relaxed);
}

pub(super) fn asked_3_1() -> bool {
    THREE.load(Relaxed)
}

/// Which versions are tried, one after the other: the newest 3.1 if the player wants that one, then as in frame generation the library's own choice and
/// each of FSR 3. A player's own library (`fsr4_int8`) may have no 3.1: then it is as if nobody had asked.
fn tried(offered: &[(u64, String)], three: bool) -> Vec<Option<u64>> {
    let mut all = super::fsrfg::tried(offered);
    let newest = offered.iter().find(|(_, name)| three && name.starts_with("3.1")).map(|(id, _)| Some(*id));
    if let Some(at) = newest.and_then(|newest| all.iter().position(|&one| one == newest)) {
        all[..=at].rotate_right(1);
    }
    all
}

/// AMD's folder with the player's upscaler (`home`\fsr4-int8) in the place of AMD's: a copy, `home`\amd-fidelityfx-int8, as in Darner.
fn with_own(home: &Path, amd: &Path) -> Result<PathBuf, String> {
    let theirs = home.join("fsr4-int8").join(UPSCALER);
    if !theirs.is_file() {
        return Err(format!("{} is not there", theirs.display()));
    }
    let made = home.join("amd-fidelityfx-int8");
    let copy = |from: &Path, to: &Path| -> std::io::Result<()> {
        // (What is the same already may be in use by another program.)
        let bytes = std::fs::read(from)?;
        if std::fs::read(to).is_ok_and(|b| b == bytes) { Ok(()) } else { std::fs::write(to, bytes) }
    };
    let fill = || -> std::io::Result<()> {
        std::fs::create_dir_all(&made)?;
        for entry in std::fs::read_dir(amd)? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.file_type()?.is_file() && !name.to_string_lossy().eq_ignore_ascii_case(UPSCALER) {
                copy(&entry.path(), &made.join(name))?;
            }
        }
        copy(&theirs, &made.join(UPSCALER))
    };
    fill().map_err(|e| format!("{} is not made: {e}", made.display()))?;
    Ok(made)
}

const VERSIONS: u64 = 4;
const PROVIDER: u64 = 6;
pub(super) const BACKEND: u64 = 2;
/// Beside a creation: the version to make it with in the place of the library's own choice.
pub(super) const THIS_VERSION: u64 = 5;
const CREATE: u64 = 0x1_0000;
const VERSION: u64 = 0x1_000B;
/// Of frame generation ([`super::fsrfg`]).
pub(super) const CREATE_GENERATOR: u64 = 0x2_0001;

/// Every description begins with its kind and the next one of its chain.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Header {
    pub(super) kind: u64,
    pub(super) next: *mut Header,
}

pub(super) const fn alone(kind: u64) -> Header {
    Header { kind, next: std::ptr::null_mut() }
}

#[repr(C)]
pub(super) struct Backend {
    pub(super) header: Header,
    pub(super) device: *mut c_void,
}

#[repr(C)]
struct Version {
    header: Header,
    version: u32,
}

#[repr(C)]
struct Versions {
    header: Header,
    of: u64,
    device: *mut c_void,
    count: *mut u64,
    ids: *mut u64,
    names: *mut *const i8,
}

#[repr(C)]
struct Provider {
    header: Header,
    id: u64,
    name: *const i8,
}

type Message = unsafe extern "C" fn(kind: u32, text: *const u16);

#[repr(C)]
#[derive(Clone, Copy)]
struct Create {
    header: Header,
    flags: u32,
    most: [u32; 2],
    output: [u32; 2],
    message: Option<Message>,
}

/// A texture in a description.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Named {
    resource: *mut c_void,
    kind: u32,
    format: u32,
    width: u32,
    height: u32,
    depth: u32,
    levels: u32,
    flags: u32,
    usage: u32,
    state: u32,
}

pub(super) const NONE: Named = Named { resource: std::ptr::null_mut(), kind: 0, format: 0, width: 0, height: 0, depth: 0, levels: 0, flags: 0, usage: 0, state: 0 };
/// As every list of ours finds and leaves a texture ([`super::passes::Is::Home`]). The library turns textures with the older kind of barriers, which
/// may only begin where a texture lies at home.
pub(super) const AT_HOME: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
struct Picture {
    header: Header,
    list: *mut c_void,
    /// The picture, depth, movement, exposure, two masks, and where it goes.
    textures: [Named; 7],
    jitter: [f32; 2],
    vectors: [f32; 2],
    render: [u32; 2],
    output: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    milliseconds: f32,
    pre_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(size_of::<Named>() == 0x30 && size_of::<Create>() == 0x30 && size_of::<Picture>() == 0x1B0);
    assert!(std::mem::offset_of!(Picture, jitter) == 0x168 && std::mem::offset_of!(Picture, sharpness) == 0x18C && std::mem::offset_of!(Picture, reset) == 0x198);
};

/// Where the picture goes, in [`Picture::textures`].
pub(super) const OUT: usize = 6;

/// The library's functions. A context is for one thread at a time.
pub(super) struct Library {
    pub(super) create: unsafe extern "C" fn(*mut *mut c_void, *mut Header, *const c_void) -> u32,
    pub(super) destroy: unsafe extern "C" fn(*mut *mut c_void, *const c_void) -> u32,
    pub(super) configure: unsafe extern "C" fn(*mut *mut c_void, *const Header) -> u32,
    pub(super) query: unsafe extern "C" fn(*mut *mut c_void, *mut Header) -> u32,
    pub(super) dispatch: unsafe extern "C" fn(*mut *mut c_void, *const Header) -> u32,
}

static FSR: OnceLock<Library> = OnceLock::new();
/// The one that was made last.
static MADE: Mutex<Option<String>> = Mutex::new(None);

/// For the panels.
pub(super) fn version() -> Option<String> {
    MADE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
/// It has an upscaler for this card. (It may have pictures between two and no upscaler.)
static UPSCALES: AtomicBool = AtomicBool::new(false);

/// Whether FSR is to be had.
pub(super) fn there() -> bool {
    UPSCALES.load(Relaxed) && FSR.get().is_some()
}

/// AMD's library, whatever it has for this card.
pub(super) fn library() -> Option<&'static Library> {
    FSR.get()
}

/// Loads the library of `folder` and asks it what it has for this card.
fn prepare(device: &ID3D12Device, folder: &Path) -> Result<String, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let path = std::path::absolute(folder.join(LIBRARY)).map_err(|e| e.to_string())?;
    let name: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str()).chain([0]).collect();
    // SAFETY: a text with an end. (The libraries it needs are looked for beside it.)
    let library = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if library.is_null() {
        return Err(format!("{} cannot be loaded: {}", path.display(), std::io::Error::last_os_error()));
    }
    let export = |name: &CStr| {
        // SAFETY: a library that stays, a text with an end.
        unsafe { GetProcAddress(library, name.as_ptr().cast()) }.map(|f| f as usize).ok_or_else(|| format!("{LIBRARY} has no {}", name.to_string_lossy()))
    };
    // SAFETY: the exports by their header.
    let fsr = unsafe {
        Library {
            create: std::mem::transmute::<usize, unsafe extern "C" fn(*mut *mut c_void, *mut Header, *const c_void) -> u32>(export(c"ffxCreateContext")?),
            destroy: std::mem::transmute::<usize, unsafe extern "C" fn(*mut *mut c_void, *const c_void) -> u32>(export(c"ffxDestroyContext")?),
            configure: std::mem::transmute::<usize, unsafe extern "C" fn(*mut *mut c_void, *const Header) -> u32>(export(c"ffxConfigure")?),
            query: std::mem::transmute::<usize, unsafe extern "C" fn(*mut *mut c_void, *mut Header) -> u32>(export(c"ffxQuery")?),
            dispatch: std::mem::transmute::<usize, unsafe extern "C" fn(*mut *mut c_void, *const Header) -> u32>(export(c"ffxDispatch")?),
        }
    };
    let of = |kind| versions(&fsr, device, kind);
    let (upscalers, generators) = (of(CREATE), of(CREATE_GENERATOR));
    let names = |versions: &[(u64, String)]| versions.iter().map(|v| v.1.as_str()).collect::<Vec<_>>().join(", ");
    super::generate::offered_by_amd(match generators.is_empty() {
        true => Err(format!("{} has no frame generation for this card (is {GENERATOR} beside it?)", path.display())),
        false => Ok(names(&generators)),
    });
    let _ = FSR.set(fsr);
    if upscalers.is_empty() {
        return Err(format!("{} has no upscaler for this card (is {UPSCALER} beside it?)", path.display()));
    }
    UPSCALES.store(true, Relaxed);
    Ok(format!("{}; versions: {}", path.display(), names(&upscalers)))
}

pub(super) fn text(name: *const i8) -> String {
    if name.is_null() {
        return "?".into();
    }
    // SAFETY: a text with an end, which the library keeps.
    unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
}

/// What it has for this card of what `kind` creates, the newest first: numbers and names.
pub(super) fn versions(fsr: &Library, device: &ID3D12Device, kind: u64) -> Vec<(u64, String)> {
    let mut count = 0u64;
    let mut ask = Versions { header: alone(VERSIONS), of: kind, device: device.as_raw(), count: &mut count, ids: std::ptr::null_mut(), names: std::ptr::null_mut() };
    // SAFETY: a question without a context, and a place for the number.
    if unsafe { (fsr.query)(std::ptr::null_mut(), &mut ask.header) } != 0 || count == 0 {
        return Vec::new();
    }
    let (mut ids, mut names) = (vec![0u64; count as usize], vec![std::ptr::null(); count as usize]);
    (ask.ids, ask.names) = (ids.as_mut_ptr(), names.as_mut_ptr());
    // SAFETY: room for as many as it said.
    if unsafe { (fsr.query)(std::ptr::null_mut(), &mut ask.header) } != 0 {
        return Vec::new();
    }
    ids.into_iter().zip(names.into_iter().map(text)).collect()
}

/// The version a context works with, as the library names it.
pub(super) fn provider(fsr: &Library, context: &mut *mut c_void) -> String {
    let mut provider = Provider { header: alone(PROVIDER), id: 0, name: std::ptr::null() };
    // SAFETY: a context of the library's, and a place for the answer.
    let named = unsafe { (fsr.query)(context, &mut provider.header) } == 0;
    text(if named { provider.name } else { std::ptr::null() })
}

/// Gets FSR ready if there is a folder with it: the one `LARP_FSR_PATH` names, or `fsr` beside the program.
pub(super) fn install(device: &ID3D12Device) {
    let named: Option<PathBuf> = std::env::var_os("LARP_FSR_PATH").filter(|p| !p.is_empty()).map(PathBuf::from);
    let beside = || crate::mods::beside("fsr");
    // (A folder somebody names is taken as it is.)
    let own = OWN.load(Relaxed) && named.is_none();
    let Some(mut folder) = named.or_else(beside).filter(|f| f.join(LIBRARY).is_file()) else {
        let why = format!("there is no {LIBRARY} in the folder fsr beside the program, or in LARP_FSR_PATH");
        tracing::info!("FSR: not to be had: {why}");
        super::generate::offered_by_amd(Err(why));
        return;
    };
    if own {
        let home = crate::settings::home();
        match home.ok_or("there is no folder for it".to_owned()).and_then(|home| with_own(&home, &folder)) {
            Ok(made) => {
                tracing::info!("FSR: with the player's own upscaler (FSR 4 INT8 model), in {}", made.display());
                folder = made;
            }
            Err(why) => tracing::warn!("FSR: AMD's own upscaler, not the FSR 4 INT8 model: {why}"),
        }
    }
    match prepare(device, &folder) {
        Ok(what) => tracing::info!("FSR: ready ({what})"),
        Err(why) => {
            tracing::warn!("FSR: not to be had: {why}");
            // (Unless it said better already.)
            super::generate::offered_by_amd(Err(why));
        }
    }
}

/// What the library has to say.
unsafe extern "C" fn message(kind: u32, text: *const u16) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    // SAFETY: a text with an end, there for the call.
    let text = unsafe { String::from_utf16_lossy(windows::core::PCWSTR(text).as_wide()) };
    tracing::warn!("FSR: the library says ({}): {}", if kind == 0 { "an error" } else { "a warning" }, text.trim_end());
}

/// The mark that lets the library find the exposure itself.
const FINDS_EXPOSURE: u32 = 1 << 5;

/// `LARP_FSR_AUTO_EXPOSURE=0`: the library does not find it itself, and has the engine's alone. `LARP_FSR_PRE_EXPOSURE=<number above 0>`: what the picture
/// was multiplied with before, in the place of what the engine says. (Tequila's switches.)
struct Exposure {
    found: bool,
    before: Option<f32>,
}

impl Exposure {
    fn of(found: Option<&str>, before: Option<&str>) -> Exposure {
        let off = |v: &str| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no");
        Exposure { found: !found.is_some_and(off), before: before.and_then(|v| v.trim().parse().ok()).filter(|v: &f32| v.is_finite() && *v > 0.0) }
    }

    fn asked() -> &'static Exposure {
        static ASKED: OnceLock<Exposure> = OnceLock::new();
        let said = |name: &str| std::env::var(name).ok();
        ASKED.get_or_init(|| Exposure::of(said("LARP_FSR_AUTO_EXPOSURE").as_deref(), said("LARP_FSR_PRE_EXPOSURE").as_deref()))
    }

    /// (A nought, or what is no number, would stay in the library's memory of the pictures before: blobs of black or pink.)
    fn before(&self, engines: f32) -> f32 {
        self.before.unwrap_or(if engines.is_finite() && engines > 0.0 { engines } else { 1.0 })
    }
}

/// A context of the library's.
pub(super) struct Context(*mut c_void);

// SAFETY: the library's name for something, used by one thread at a time (whoever holds the engine's contexts).
unsafe impl Send for Context {}

impl Drop for Context {
    /// (Only when the card is through with all it recorded.)
    fn drop(&mut self) {
        if let Some(fsr) = FSR.get() {
            // SAFETY: made by the library, and nobody uses it any more.
            unsafe { (fsr.destroy)(&mut self.0, std::ptr::null()) };
        }
    }
}

impl Context {
    /// What the engine describes, made for our device.
    ///
    /// # Safety
    /// `desc` is the engine's description of an upscaler, with its chain.
    pub(super) unsafe fn new(device: &ID3D12Device, desc: *const u8, three: bool) -> Result<Context, String> {
        let fsr = FSR.get().ok_or("it is not there")?;
        // SAFETY: by contract.
        let mut engine = unsafe { desc.cast::<Create>().read_unaligned() };
        if !Exposure::asked().found {
            engine.flags &= !FINDS_EXPOSURE;
        }
        // (The headers its descriptions are from: in the chain, beside the console's device.)
        let (mut next, mut version) = (engine.header.next, None::<u32>);
        for _ in 0..8 {
            if next.is_null() {
                break;
            }
            // SAFETY: by contract; the kind says what it is.
            unsafe {
                let header = next.read_unaligned();
                if header.kind == VERSION {
                    version = Some(next.cast::<Version>().read_unaligned().version);
                }
                next = header.next;
            }
        }
        let offered = versions(fsr, device, CREATE);
        if three && !offered.iter().any(|(_, name)| name.starts_with("3.1")) {
            tracing::warn!("FSR: 3.1 is asked for, but the library has only {:?}; it picks one itself", offered.iter().map(|o| o.1.as_str()).collect::<Vec<_>>());
        }
        let mut answer = Err(String::new());
        // (The library may name a version and then not make it, for want of a driver, a card or memory. FSR 3 runs on every card.)
        for this in tried(&offered, three) {
            let mut this_one = This { header: alone(THIS_VERSION), version: this.unwrap_or(0) };
            let after = if this.is_some() { &raw mut this_one.header } else { std::ptr::null_mut() };
            let mut version = version.map(|version| Version { header: Header { kind: VERSION, next: after }, version });
            let next = version.as_mut().map_or(after, |version| &raw mut version.header);
            let mut backend = Backend { header: Header { kind: BACKEND, next }, device: device.as_raw() };
            let mut create = Create { header: Header { kind: CREATE, next: &mut backend.header }, message: Some(message), ..engine };
            let mut made = std::ptr::null_mut();
            // SAFETY: a chain of our descriptions, there for the call.
            let said = unsafe { (fsr.create)(&mut made, &mut create.header, std::ptr::null()) };
            if said == 0 && !made.is_null() {
                answer = Ok(Context(made));
                break;
            }
            let name = this.and_then(|this| offered.iter().find(|o| o.0 == this)).map_or("the library's choice", |o| o.1.as_str());
            let why = format!("{:?} to {:?} is refused ({said})", engine.most, engine.output);
            tracing::warn!("FSR: {name}: {why}");
            answer = Err(why);
        }
        let mut context = answer?;
        let version = provider(fsr, &mut context.0);
        tracing::info!("FSR: made for at most {:?} to {:?}, marks {:#x}: {version}", engine.most, engine.output, engine.flags);
        *MADE.lock().unwrap_or_else(|e| e.into_inner()) = Some(version);
        Ok(context)
    }

    /// The engine's question, if the library answers those.
    ///
    /// # Safety
    /// `desc` is the engine's description of a question, with places for the answers.
    pub(super) unsafe fn query(&mut self, desc: *const u8) -> Option<u32> {
        // SAFETY: by contract.
        let words = match unsafe { desc.cast::<u64>().read_unaligned() } {
            0x1_0004 => 4,
            0x1_0005 => 5,
            0x1_0008 => 3,
            _ => return None,
        };
        let mut copy = [0u64; 5];
        // SAFETY: as long as a question of its kind is.
        unsafe { std::ptr::copy_nonoverlapping(desc, copy.as_mut_ptr().cast(), 8 * words) };
        copy[1] = 0;
        // SAFETY: a context of the library's, a question it knows.
        Some(unsafe { (FSR.get()?.query)(&mut self.0, copy.as_mut_ptr().cast()) })
    }

    /// Records a picture. The textures, in the order the description has them, are at home and are left there.
    ///
    /// # Safety
    /// `desc` is the engine's description of a picture; `list` is open and ours, and what is named stays until the card is through with it.
    pub(super) unsafe fn record(&mut self, list: &ID3D12GraphicsCommandList7, desc: *const u8, textures: [Option<&ID3D12Resource>; OUT + 1], sharpness: f32) -> Result<(), String> {
        let fsr = FSR.get().ok_or("it is not there")?;
        // SAFETY: by contract.
        let mut picture = unsafe { desc.cast::<Picture>().read_unaligned() };
        picture.header.next = std::ptr::null_mut();
        picture.list = list.as_raw();
        for (named, texture) in picture.textures.iter_mut().zip(textures) {
            *named = texture.map_or(NONE, |t| describe(t));
        }
        (picture.sharpen, picture.sharpness) = (u8::from(sharpness > 0.0), sharpness);
        picture.pre_exposure = Exposure::asked().before(picture.pre_exposure);
        // SAFETY: by contract.
        match unsafe { (fsr.dispatch)(&mut self.0, &picture.header) } {
            0 => Ok(()),
            said => Err(format!("the library refuses a picture ({said})")),
        }
    }
}

/// The library's number for a format (0: it has none).
pub(super) fn number(format: DXGI_FORMAT) -> u32 {
    match format {
        DXGI_FORMAT_R32G32B32A32_TYPELESS => 1,
        DXGI_FORMAT_R32G32B32A32_UINT => 2,
        DXGI_FORMAT_R32G32B32A32_FLOAT => 3,
        DXGI_FORMAT_R16G16B16A16_FLOAT => 4,
        DXGI_FORMAT_R32G32_FLOAT => 6,
        DXGI_FORMAT_X32_TYPELESS_G8X24_UINT | DXGI_FORMAT_X24_TYPELESS_G8_UINT | DXGI_FORMAT_R8_UINT => 7,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_R24_UNORM_X8_TYPELESS | DXGI_FORMAT_R32_UINT => 8,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => 9,
        DXGI_FORMAT_R8G8B8A8_UNORM => 10,
        DXGI_FORMAT_R8G8B8A8_SNORM => 11,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => 12,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => 13,
        DXGI_FORMAT_B8G8R8A8_UNORM => 14,
        DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => 15,
        DXGI_FORMAT_R11G11B10_FLOAT => 16,
        DXGI_FORMAT_R10G10B10A2_UNORM => 17,
        DXGI_FORMAT_R16G16_FLOAT => 18,
        DXGI_FORMAT_R16G16_UINT => 19,
        DXGI_FORMAT_R16_FLOAT => 21,
        DXGI_FORMAT_R16_UINT => 22,
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_R16_UNORM => 23,
        DXGI_FORMAT_R16_SNORM => 24,
        DXGI_FORMAT_R8_UNORM | DXGI_FORMAT_A8_UNORM => 25,
        DXGI_FORMAT_R8G8_UNORM => 26,
        DXGI_FORMAT_R8G8_UINT => 27,
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_FLOAT => 28,
        DXGI_FORMAT_R9G9B9E5_SHAREDEXP => 29,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => 30,
        DXGI_FORMAT_R32G32_TYPELESS => 31,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => 32,
        DXGI_FORMAT_R16G16_TYPELESS => 33,
        DXGI_FORMAT_R16_TYPELESS => 34,
        DXGI_FORMAT_R8_TYPELESS => 35,
        DXGI_FORMAT_R8G8_TYPELESS => 36,
        DXGI_FORMAT_R32_TYPELESS => 37,
        DXGI_FORMAT_R8_SNORM => 39,
        _ => 0,
    }
}

/// A texture at home, as the library has it described.
pub(super) fn describe(texture: &ID3D12Resource) -> Named {
    // SAFETY: a plain query.
    let desc = unsafe { texture.GetDesc() };
    let depth = match desc.Format {
        DXGI_FORMAT_D16_UNORM | DXGI_FORMAT_D32_FLOAT => 1 << 2,
        DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => 1 << 2 | 1 << 5,
        _ => 0,
    };
    let kind = match (desc.Dimension, desc.DepthOrArraySize) {
        (D3D12_RESOURCE_DIMENSION_TEXTURE1D, _) => 1,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, 6) => 3,
        (D3D12_RESOURCE_DIMENSION_TEXTURE2D, _) => 2,
        (D3D12_RESOURCE_DIMENSION_TEXTURE3D, _) => 4,
        _ => 0,
    };
    Named {
        resource: texture.as_raw(),
        kind,
        format: number(desc.Format),
        width: desc.Width as u32,
        height: desc.Height,
        depth: desc.DepthOrArraySize.into(),
        levels: desc.MipLevels.into(),
        flags: 0,
        usage: depth | if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS) { 1 << 1 } else { 0 },
        state: AT_HOME,
    }
}

#[cfg(test)]
#[path = "fsr_tests.rs"]
mod tests;
