//! AMD GPU Services (AGS 6.3): the device by way of AMD's own library, where there is one.
//!
//! AMD's driver turns the instructions that only its cards have (HLSL's `AmdExtD3D...`) into the real ones on a device that
//! `agsDriverExtensionsDX12_CreateDevice` made, and on no other. One program serves every card here, so nothing of this is settled when it is built:
//! the library is loaded while the program runs, by its full path beside the program, and only for a card of AMD's ([`device`]). Without it, or when it
//! or the driver refuses, the card gets the ordinary device it always had. On other makers' cards the library is not even looked for.
//!
//! What the driver has is kept with the card ([`super::card::ags`]). **Nothing uses it yet:** a program with such an instruction also needs
//! [`INTRINSICS_SPACE`] in its root signature. And AMD's driver keeps its shader cache by the name given here, so the first start with the library (and
//! the first without it again) compiles anew.
//!
//! `LARP_PC_AMD_AGS=0`: the library is never loaded. `=1`: the log warns if there is none. Otherwise it is used if it is there. Tequila does not bring it.
//!
//! After EngineHook's `ags.rs` and `device_ags.rs` (GPL-3.0-or-later), where it is a build of its own. Layouts and values: `amd_ags.h` of AGS 6.3.1 (MIT).
use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::Graphics::Direct3D::{D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_12_0};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter1;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{GUID, HSTRING, Interface, PCSTR, w};

const AMD: u32 = 0x1002;
const LIBRARY: &str = "amd_ags_x64.dll";

const fn version(major: i32, minor: i32, patch: i32) -> i32 {
    major << 22 | minor << 12 | patch
}
/// The header the layouts here are from.
const VERSION: i32 = version(6, 3, 1);

/// `AGS_DX12_SHADER_INTRINSICS_SPACE_ID`: the register space whose `u0` carries the instructions, as no slot of its own is asked for.
#[allow(dead_code)] // (For the first program that has any.)
pub(super) const INTRINSICS_SPACE: u32 = 0x7FFF_0ADE;

/// `AGSDX12ExtensionsSupported`, lowest bit first.
const NAMES: [&str; 13] = [
    "intrinsics16", "intrinsics17", "userMarkers", "appRegistration", "UAVBindSlot", "intrinsics19", "baseVertex", "baseInstance", "getWaveSize",
    "floatConversion", "readLaneAt", "rayHitToken", "shaderClock",
];
/// ReadFirstLane, ReadLane, LaneID, Swizzle, Ballot, MBCount, Min3, Med3, Max3, barycentrics.
pub(super) const INTRINSICS16: u32 = 1 << 0;

/// What AMD's driver has on the device the renderer draws with. (Nothing of it on a device that AGS did not make.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Capabilities {
    /// By [`NAMES`].
    extensions: u32,
    /// The fewest and the most lanes of a wave.
    lanes: [u32; 2],
}

impl Capabilities {
    fn of(device: &ID3D12Device, extensions: u32) -> Capabilities {
        let mut waves = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
        // SAFETY: a plain query into our own structure.
        let known = unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, (&raw mut waves).cast(), size_of_val(&waves) as u32) }.is_ok();
        Capabilities { extensions, lanes: if known && waves.WaveOps.as_bool() { [waves.WaveLaneCountMin, waves.WaveLaneCountMax] } else { [0; 2] } }
    }

    /// Whether the driver has all of these.
    pub(super) fn has(self, extensions: u32) -> bool {
        self.extensions & extensions == extensions
    }

    pub(super) fn intrinsics(self) -> bool {
        self.has(INTRINSICS16)
    }

    pub(super) fn wave64(self) -> bool {
        self.lanes[0] <= 64 && self.lanes[1] >= 64
    }

    fn line(self) -> String {
        let names: Vec<_> = NAMES.iter().enumerate().filter(|&(i, _)| self.has(1 << i)).map(|(_, name)| *name).collect();
        let names = if names.is_empty() { "no extensions".into() } else { names.join(", ") };
        format!("intrinsics {}, wave64 {}, {} to {} lanes; {names} ({:#x})", self.intrinsics(), self.wave64(), self.lanes[0], self.lanes[1], self.extensions)
    }
}

// ---- The library's side ------------------------------------------------------------------------------------------------------------------

#[repr(C)]
struct Configuration {
    alloc: *const c_void,
    free: *const c_void,
}

#[repr(C)]
struct GpuInfo {
    driver: *const c_char,
    software: *const c_char,
    count: i32,
    devices: *const c_void,
}

#[repr(C)]
struct Creation {
    adapter: *mut c_void,
    iid: GUID,
    level: D3D_FEATURE_LEVEL,
}

#[repr(C)]
struct Extension {
    app: *const u16,
    engine: *const u16,
    app_version: u32,
    engine_version: u32,
    uav_slot: u32,
}

#[repr(C)]
struct Returned {
    device: *mut c_void,
    extensions: u32,
}

type GetVersion = unsafe extern "C" fn() -> i32;
type Initialize = unsafe extern "C" fn(i32, *const Configuration, *mut *mut c_void, *mut GpuInfo) -> i32;
type DeInitialize = unsafe extern "C" fn(*mut c_void) -> i32;
type CreateDevice = unsafe extern "C" fn(*mut c_void, *const Creation, *const Extension, *mut Returned) -> i32;
type DestroyDevice = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut u32) -> i32;

#[derive(Clone, Copy)]
struct Api {
    version: GetVersion,
    initialize: Initialize,
    deinitialize: DeInitialize,
    create: CreateDevice,
    destroy: DestroyDevice,
}

/// The library, loaded until this goes.
struct Library(HMODULE);

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: our own reference, and nothing of the library is called behind this.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

/// Why there is no device by way of AGS.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    Missing,
    Export(&'static str),
    Version(i32),
    /// With the library's `AGSReturnCode` (6: no driver of AMD's).
    Initialize(i32),
    Create(i32),
}

fn load(path: &Path) -> Result<(Library, Api), Refusal> {
    // SAFETY: a full path, so no other folder is looked in.
    let library = Library(unsafe { LoadLibraryW(&HSTRING::from(path.as_os_str())) }.map_err(|_| Refusal::Missing)?);
    macro_rules! export {
        ($name:literal as $kind:ty) => {
            // SAFETY: a text with an end, and the function's type by the header (`AMD_AGS_API`: C's convention).
            unsafe {
                let f = GetProcAddress(library.0, PCSTR(concat!($name, "\0").as_ptr())).ok_or(Refusal::Export($name))?;
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $kind>(f)
            }
        };
    }
    let api = Api {
        version: export!("agsGetVersionNumber" as GetVersion),
        initialize: export!("agsInitialize" as Initialize),
        deinitialize: export!("agsDeInitialize" as DeInitialize),
        create: export!("agsDriverExtensionsDX12_CreateDevice" as CreateDevice),
        destroy: export!("agsDriverExtensionsDX12_DestroyDevice" as DestroyDevice),
    };
    Ok((library, api))
}

/// What `agsInitialize` made, until this goes. (The library goes behind it.)
struct Context {
    at: *mut c_void,
    api: Api,
    driver: String,
    _library: Option<Library>,
}

impl Context {
    fn new(api: Api, library: Option<Library>) -> Result<Context, Refusal> {
        // SAFETY: a plain question.
        let has = unsafe { (api.version)() };
        // (The layouts are those of 6.3, whatever the patch.)
        if has >> 12 != VERSION >> 12 {
            return Err(Refusal::Version(has));
        }
        let configuration = Configuration { alloc: std::ptr::null(), free: std::ptr::null() };
        let mut at = std::ptr::null_mut();
        let mut info = GpuInfo { driver: std::ptr::null(), software: std::ptr::null(), count: 0, devices: std::ptr::null() };
        // SAFETY: live structures with the header's layouts.
        let code = unsafe { (api.initialize)(VERSION, &configuration, &mut at, &mut info) };
        if code != 0 || at.is_null() {
            return Err(Refusal::Initialize(code));
        }
        // SAFETY: nothing, or a text with an end that lives as long as the context.
        let text = |p: *const c_char| if p.is_null() { "?".into() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() };
        let driver = format!("{} (Radeon Software {})", text(info.driver), text(info.software));
        Ok(Context { at, api, driver, _library: library })
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the library's own, given back once; its device went before it ([`Session`]).
        let code = unsafe { (self.api.deinitialize)(self.at) };
        if code != 0 {
            tracing::warn!(code, "PC renderer: AMD's AGS did not end in good order");
        }
    }
}

/// A device AGS made, as the library counts it: one reference is the library's to let go of. Drop it behind every other use of the device.
pub(super) struct Session {
    device: *mut c_void,
    context: Context,
}

// SAFETY: AGS's context and a D3D12 device belong to no thread, and only one holds this at a time.
unsafe impl Send for Session {}

impl Session {
    fn new(context: Context, adapter: &IDXGIAdapter1) -> Result<(Session, ID3D12Device, u32), Refusal> {
        let creation = Creation { adapter: adapter.as_raw(), iid: ID3D12Device::IID, level: D3D_FEATURE_LEVEL_12_0 };
        let name = w!("Tequila").as_ptr();
        // (Slot nought: `u0` in `INTRINSICS_SPACE`, which every driver takes.)
        let extension = Extension { app: name, engine: name, app_version: 0, engine_version: 0, uav_slot: 0 };
        let mut made = Returned { device: std::ptr::null_mut(), extensions: 0 };
        // SAFETY: a live context and card, and live structures with the header's layouts.
        let code = unsafe { (context.api.create)(context.at, &creation, &extension, &mut made) };
        // SAFETY: nothing, or the interface asked for.
        match unsafe { ID3D12Device::from_raw_borrowed(&made.device) } {
            Some(device) if code == 0 => {
                let device = device.clone();
                Ok((Session { device: made.device, context }, device, made.extensions))
            }
            _ => Err(Refusal::Create(code)),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut left = 0;
        // SAFETY: the device of this context, with the reference that came with it.
        let code = unsafe { (self.context.api.destroy)(self.context.at, self.device, &mut left) };
        if code != 0 {
            tracing::warn!(code, left, "PC renderer: AMD's AGS did not let go of the device");
        }
    }
}

// ---- The renderer's side -----------------------------------------------------------------------------------------------------------------

/// What `LARP_PC_AMD_AGS` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wish {
    Never,
    IfThere,
    Wanted,
}

fn wish(value: Option<&str>) -> Wish {
    match value.map(str::trim) {
        _ if !super::dlss_inputs::unless_off(value) => Wish::Never,
        None | Some("") => Wish::IfThere,
        Some(_) => Wish::Wanted,
    }
}

fn beside_the_program() -> Option<PathBuf> {
    std::env::current_exe().ok().map(|exe| exe.with_file_name(LIBRARY))
}

/// The device of a card of AMD's by way of AGS. `None`: make an ordinary one. Keep the session ([`keep`]), or drop it behind the device.
pub(super) fn device(card: &IDXGIAdapter1, vendor: u32) -> Option<(Session, ID3D12Device, Capabilities)> {
    let wish = wish(std::env::var("LARP_PC_AMD_AGS").ok().as_deref());
    device_with(card, vendor, wish, beside_the_program, |path| load(path).and_then(|(library, api)| Context::new(api, Some(library))))
}

fn device_with(
    card: &IDXGIAdapter1, vendor: u32, wish: Wish, path: impl FnOnce() -> Option<PathBuf>, open: impl FnOnce(&Path) -> Result<Context, Refusal>,
) -> Option<(Session, ID3D12Device, Capabilities)> {
    if vendor != AMD || wish == Wish::Never {
        return None;
    }
    match path().ok_or(Refusal::Missing).and_then(|path| open(&path)).and_then(|context| Session::new(context, card)) {
        Ok((session, device, extensions)) => {
            let can = Capabilities::of(&device, extensions);
            tracing::info!("PC renderer: the device was made by AMD's AGS, driver {}: {} (LARP_PC_AMD_AGS)", session.context.driver, can.line());
            Some((session, device, can))
        }
        Err(Refusal::Missing) if wish == Wish::IfThere => None,
        Err(why) => {
            tracing::warn!("PC renderer: no device by way of AMD's AGS ({why:?}), an ordinary one is made ({LIBRARY} 6.3 belongs beside the program)");
            None
        }
    }
}

static KEPT: Mutex<Option<Session>> = Mutex::new(None);

/// The card's device is this one's: it stays until [`end`].
pub(super) fn keep(session: Option<Session>) {
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = session;
}

/// The game ends in good order: AGS lets go of its device, its context and itself. (The device stays for as long as others have it.)
pub(super) fn end() {
    let session = KEPT.lock().unwrap_or_else(PoisonError::into_inner).take();
    drop(session);
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::mem::offset_of;

    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory4};

    use super::*;

    thread_local! {
        /// What was called of the library below, in order.
        static CALLS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        static FAILS: Cell<&'static str> = const { Cell::new("") };
        static LEFT: Cell<u32> = const { Cell::new(0) };
    }

    const CONTEXT: *mut c_void = 0x1234 as *mut c_void;

    fn called(name: &'static str) -> i32 {
        CALLS.with_borrow_mut(|calls| calls.push(name));
        i32::from(FAILS.get() == name)
    }

    unsafe extern "C" fn get_version() -> i32 {
        if FAILS.get() == "version" { version(5, 4, 1) } else { version(6, 3, 0) }
    }
    unsafe extern "C" fn initialize(version: i32, _: *const Configuration, context: *mut *mut c_void, info: *mut GpuInfo) -> i32 {
        assert_eq!(version, 0x0180_3001);
        let code = called("initialize");
        if code == 0 {
            // SAFETY: the caller's places.
            unsafe {
                *context = CONTEXT;
                (*info).driver = c"32.0".as_ptr();
            }
        }
        code
    }
    unsafe extern "C" fn deinitialize(context: *mut c_void) -> i32 {
        assert_eq!(context, CONTEXT);
        called("deinitialize")
    }
    unsafe extern "C" fn create(context: *mut c_void, how: *const Creation, extension: *const Extension, out: *mut Returned) -> i32 {
        assert_eq!(context, CONTEXT);
        let code = called("create");
        if code == 0 {
            // SAFETY: the caller's structures.
            unsafe {
                assert_eq!((*how).iid, ID3D12Device::IID);
                assert_eq!(windows::core::PCWSTR((*extension).app).to_string().unwrap(), "Tequila");
                assert_eq!((*extension).uav_slot, 0);
                let mut device: Option<ID3D12Device> = None;
                D3D12CreateDevice(IDXGIAdapter1::from_raw_borrowed(&(*how).adapter).unwrap(), (*how).level, &mut device).unwrap();
                out.write(Returned { device: device.unwrap().into_raw(), extensions: INTRINSICS16 | 1 << 8 });
            }
        }
        code
    }
    unsafe extern "C" fn destroy(context: *mut c_void, device: *mut c_void, left: *mut u32) -> i32 {
        assert_eq!(context, CONTEXT);
        // SAFETY: the reference `create` gave.
        unsafe {
            *left = (Interface::vtable(&*std::mem::ManuallyDrop::new(ID3D12Device::from_raw(device))).base__.base__.Release)(device);
            LEFT.set(*left);
        }
        called("destroy")
    }

    const FAKE: Api = Api { version: get_version, initialize, deinitialize, create, destroy };

    fn software() -> Option<IDXGIAdapter1> {
        // SAFETY: plain creations.
        unsafe { CreateDXGIFactory1::<IDXGIFactory4>().ok()?.EnumWarpAdapter().ok() }
    }

    fn somewhere() -> Option<PathBuf> {
        Some(PathBuf::from(r"C:\no such folder\amd_ags_x64.dll"))
    }

    fn with_fake(fails: &'static str) -> Option<(Session, ID3D12Device, Capabilities)> {
        CALLS.take();
        FAILS.set(fails);
        device_with(&software()?, AMD, Wish::Wanted, somewhere, |_| Context::new(FAKE, None))
    }

    #[test]
    fn the_layouts_are_the_headers() {
        assert_eq!(VERSION, 0x0180_3001);
        assert_eq!((size_of::<Configuration>(), size_of::<GpuInfo>(), size_of::<Creation>()), (16, 32, 32));
        assert_eq!((size_of::<Extension>(), size_of::<Returned>()), (32, 16));
        assert_eq!((offset_of!(GpuInfo, count), offset_of!(GpuInfo, devices)), (16, 24));
        assert_eq!((offset_of!(Creation, iid), offset_of!(Creation, level)), (8, 24));
        assert_eq!((offset_of!(Extension, engine), offset_of!(Extension, app_version), offset_of!(Extension, uav_slot)), (8, 16, 24));
        assert_eq!(offset_of!(Returned, extensions), 8);
        assert_eq!(INTRINSICS_SPACE, 2_147_420_894);
        // (13 bits with names and 19 without.)
        assert_eq!((NAMES[0], NAMES[8], NAMES[12]), ("intrinsics16", "getWaveSize", "shaderClock"));
    }

    #[test]
    fn the_switch_turns_it_off() {
        for off in ["0", "off", " FALSE ", "no"] {
            assert_eq!(wish(Some(off)), Wish::Never, "{off}");
        }
        assert_eq!((wish(None), wish(Some("")), wish(Some("1"))), (Wish::IfThere, Wish::IfThere, Wish::Wanted));
        let Some(card) = software() else { return };
        assert!(device_with(&card, AMD, Wish::Never, || panic!("nothing is looked for"), |_| panic!("nothing is loaded")).is_none());
    }

    #[test]
    fn other_makers_cards_never_load_it() {
        let Some(card) = software() else { return };
        for vendor in [0x10de, 0x8086, 0x1414, 0] {
            for wish in [Wish::IfThere, Wish::Wanted] {
                assert!(device_with(&card, vendor, wish, || panic!("nothing is looked for"), |_| panic!("nothing is loaded")).is_none());
            }
        }
    }

    #[test]
    fn without_the_library_an_ordinary_device_is_made() {
        assert_eq!(load(&somewhere().unwrap()).err(), Some(Refusal::Missing));
        let Some(card) = software() else { return };
        for path in [somewhere(), None] {
            for wish in [Wish::IfThere, Wish::Wanted] {
                let path = path.clone();
                let made = device_with(&card, AMD, wish, || path, |path| load(path).and_then(|(library, api)| Context::new(api, Some(library))));
                assert!(made.is_none());
            }
        }
    }

    #[test]
    fn another_library_of_that_name_is_refused() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\version.dll");
        assert_eq!(load(&system).err(), Some(Refusal::Export("agsGetVersionNumber")));
    }

    #[test]
    fn what_was_made_is_let_go_of_when_a_later_step_fails() {
        if software().is_none() {
            return;
        }
        for (fails, calls) in [("version", &[][..]), ("initialize", &["initialize"]), ("create", &["initialize", "create", "deinitialize"])] {
            assert!(with_fake(fails).is_none(), "{fails}");
            assert_eq!(CALLS.take(), calls, "{fails}");
        }
    }

    #[test]
    fn the_end_lets_go_of_the_device_then_the_context_once() {
        let Some((session, device, can)) = with_fake("") else { return };
        assert!(can.intrinsics() && can.has(1 << 8) && !can.has(INTRINSICS16 | 1 << 1));
        keep(Some(session));
        assert_eq!(CALLS.take(), ["initialize", "create"]);
        end();
        assert_eq!(CALLS.take(), ["destroy", "deinitialize"]);
        // The library's reference is gone and the renderer's own still good.
        assert!(LEFT.get() >= 1);
        // SAFETY: a plain question.
        assert!(unsafe { device.GetDeviceRemovedReason() }.is_ok());
        end();
        assert_eq!(CALLS.take(), [""; 0]);
    }

    #[test]
    fn a_card_that_is_refused_leaves_no_reference() {
        // (As the loop in `card::make` has them: the device goes first.)
        let count = || {
            let (session, device, _) = with_fake("")?;
            drop(device);
            drop(session);
            Some(LEFT.get())
        };
        // (Other tests may hold the one software device of this process, so its count is compared.)
        let Some(first) = count() else { return };
        assert_eq!(count(), Some(first));
    }

    #[test]
    fn what_the_driver_has_is_said_by_name() {
        let can = Capabilities { extensions: INTRINSICS16 | 1 << 12, lanes: [32, 64] };
        assert!(can.intrinsics() && can.wave64());
        assert_eq!(can.line(), "intrinsics true, wave64 true, 32 to 64 lanes; intrinsics16, shaderClock (0x1001)");
        let none = Capabilities::default();
        assert!(!none.intrinsics() && !none.wave64());
        assert!(!Capabilities { lanes: [32, 32], ..can }.wave64());
    }

    /// With AMD's own library (`TEQUILA_TEST_AGS`: its path): all of it is there, and without a driver of AMD's it refuses and nothing stays.
    #[test]
    fn amds_own_library_is_taken() {
        let Some(path) = std::env::var_os("TEQUILA_TEST_AGS").map(PathBuf::from) else { return };
        let (library, api) = load(&path).expect("every export is there");
        // SAFETY: a plain question.
        assert_eq!(unsafe { (api.version)() }, VERSION);
        match Context::new(api, Some(library)) {
            Ok(context) => println!("AGS has begun, driver {}", context.driver),
            Err(why) => println!("AGS refuses: {why:?}"),
        }
    }
}
