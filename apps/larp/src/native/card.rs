//! Adapter selection and CPU-visible VRAM checks shared by the isolated native-card
//! process and Native's render/cvv.rs. This module must have no launcher or game state.
//! From Darner's native/card.rs and nvapi.rs (GPL-3.0-or-later).

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{GUID, Interface};

pub(crate) const NVIDIA: u32 = 0x10de;

/// The two choices needed before a device exists. Match Native settings' last valid
/// value and environment precedence without initializing the game or writing a profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) cvv: bool,
    pub(crate) adapter: Option<usize>,
}

fn toggle(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "on" => Some(true),
        "off" => Some(false),
        n => {
            let n = n.parse::<f64>().ok()?;
            [0.0, 1.0].into_iter().find(|v| (v - n).abs() < 1e-4).map(|v| v == 1.0)
        }
    }
}

fn number(value: &str, max: usize) -> Option<usize> {
    let n = value.trim().trim_start_matches('#').parse::<f64>().ok()?;
    (1..=max).find(|&i| (i as f64 - n).abs() < 1e-4)
}

pub(crate) fn options(text: &str, cvv: Option<&str>, adapter: Option<&str>) -> Options {
    let mut out = Options::default();
    let text = if text.contains('\0') { "" } else { text };
    for line in text.trim_start_matches('\u{feff}').lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        // In "adapter = #2" the first hash belongs to the choice.
        let value = value.trim_start();
        let value = if key == "adapter" { value.strip_prefix('#').unwrap_or(value) } else { value };
        let value = value.split([';', '#']).next().unwrap_or_default().trim();
        let reset = value.eq_ignore_ascii_case("default");
        match key {
            "nvapi_cvv" if reset => out.cvv = false,
            "nvapi_cvv" => out.cvv = toggle(value).unwrap_or(out.cvv),
            "adapter" if reset => out.adapter = None,
            "adapter" => out.adapter = number(value, 4).or(out.adapter),
            _ => {}
        }
    }
    if let Some(value) = cvv {
        out.cvv = match value.trim().to_ascii_lowercase().as_str() {
            "yes" | "true" => true,
            "no" | "false" => false,
            _ => toggle(value).unwrap_or(out.cvv),
        };
    }
    out.adapter = adapter.and_then(|v| number(v, 16)).or(out.adapter);
    out
}

/// Boot-local identity. Never put this in a persistent pipeline/cache key.
pub(crate) const ADAPTER_LUID: &str = "LARP_PC_ADAPTER_LUID";

pub(crate) fn luid(id: windows::Win32::Foundation::LUID) -> u64 {
    (id.HighPart as u64) << 32 | u64::from(id.LowPart)
}

pub(crate) fn parse_luid(text: &str) -> Result<u64, String> {
    let text = text.trim();
    if text.len() == 16 && text.bytes().all(|c| c.is_ascii_hexdigit()) {
        return u64::from_str_radix(text, 16).map_err(|e| e.to_string());
    }
    Err(format!("invalid {ADAPTER_LUID} (expected 16 hex digits)"))
}

/// Of cards with these names and this much memory, the places of those a player can choose: each name once, and none that has next to nothing of its
/// own while another has. (From Darner's `adapter.rs`, GPL-3.0-or-later.)
pub(crate) fn listed(cards: &[(String, u64)]) -> Vec<usize> {
    const ENOUGH: u64 = 2 << 30;
    let first = |i: usize| cards[..i].iter().all(|(name, _)| *name != cards[i].0);
    let large: Vec<_> = (0..cards.len()).filter(|&i| cards[i].1 >= ENOUGH && first(i)).collect();
    if large.is_empty() { (0..cards.len()).filter(|&i| first(i)).collect() } else { large }
}

pub(crate) fn named<T>(cards: &[(T, DXGI_ADAPTER_DESC1)]) -> Vec<(String, u64)> {
    cards.iter().map(|(_, said)| (name_of(said), said.DedicatedVideoMemory as u64)).collect()
}

pub(crate) fn name_of(said: &DXGI_ADAPTER_DESC1) -> String {
    String::from_utf16_lossy(&said.Description).trim_end_matches('\0').trim().to_owned()
}

/// DXGI can list an integrated GPU ahead of an external one, even for HIGH_PERFORMANCE.
/// Use only the descriptor here: probing UMA with a device would open the wrong GPU first.
/// Between cards that are not integrated Windows' order stands, which is also the player's choice in its
/// graphics settings: the one with more memory need not be the faster one (an RTX 3090 beside an RTX 5080).
fn comes_last(desc: &DXGI_ADAPTER_DESC1) -> bool {
    let vram = desc.DedicatedVideoMemory;
    let name = || name_of(desc).to_ascii_lowercase().replace("(tm)", "").replace('™', "");
    let integrated = match desc.VendorId {
        0x8086 => {
            let name = name();
            // Shared memory grows with system RAM even on discrete Arc A/B cards.
            name.contains("uhd") || name.contains("iris") || name.contains("arc graphics")
                || (vram < 6 << 30 && (name.contains("arc") || vram <= desc.SharedSystemMemory / 2))
        }
        0x1002 => {
            let name = name();
            name.contains("radeon graphics") || name.contains("radeon vega") && name.ends_with(" graphics")
                || name.split_once("radeon ").is_some_and(|(_, model)| {
                    // Integrated models such as 680M and 780M. RX and Pro names keep their tier.
                    matches!(model.as_bytes(), [b'0'..=b'9', b'0'..=b'9', b'0'..=b'9', b'm', ..])
                })
        }
        _ => false,
    };
    integrated || vram < 2 << 30
}

/// Keep the menu's numbering in DXGI order. A preference is a first try, while
/// a LUID from a successful preflight is binding, even if enumeration changed.
pub(crate) fn order<T>(cards: &[(T, DXGI_ADAPTER_DESC1)], which: Option<usize>, pin: Option<u64>) -> Result<Vec<usize>, String> {
    if let Some(id) = pin {
        return cards.iter().position(|(_, desc)| luid(desc.AdapterLuid) == id).map(|i| vec![i])
            .ok_or_else(|| format!("the selected adapter (LUID {id:016x}) is no longer available"));
    }
    let mut order: Vec<_> = (0..cards.len()).collect();
    if let Some(n) = which {
        // Preserve the previous fallback order, including for an unavailable preference.
        order.sort_by_key(|&i| cards[i].1.DedicatedVideoMemory < 2 << 30);
        let choice = n.checked_sub(1).and_then(|i| listed(&named(cards)).get(i).copied());
        match choice.and_then(|choice| order.iter().position(|&i| i == choice)) {
            Some(i) => order[..=i].rotate_right(1),
            None => tracing::warn!("PC renderer: no card #{n} on this PC, trying the available adapters"),
        }
    } else {
        // Stable: within the two groups Windows' order stays.
        order.sort_by_cached_key(|&i| comes_last(&cards[i].1));
    }
    Ok(order)
}

/// The cards of this PC, the one Windows (or the player, in its settings) wants for a game first.
pub(crate) fn cards() -> Result<Vec<(IDXGIAdapter1, DXGI_ADAPTER_DESC1)>, String> {
    // SAFETY: plain creations and queries.
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(|e| format!("the list of graphics cards: {e}"))?;
        let all = (0..).map_while(|i| factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok());
        Ok(all
            .filter_map(|card| card.GetDesc1().ok().map(|said| (card, said)))
            // (Windows lists a program that draws on the processor among them.)
            .filter(|(_, said)| said.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0)
            .collect())
    }
}

pub(crate) fn in_turn(which: Option<usize>) -> Result<Vec<(IDXGIAdapter1, DXGI_ADAPTER_DESC1)>, String> {
    let all = cards()?;
    let pin = std::env::var_os(ADAPTER_LUID).map(|s| parse_luid(&s.to_string_lossy())).transpose()?;
    let order = order(&all, which, pin)?;
    Ok(order.into_iter().map(|i| all[i].clone()).collect())
}

/// RtlGetVersion reports the installed build even without a compatibility manifest.
fn windows_build() -> Option<u32> {
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version: *mut OSVERSIONINFOW) -> i32;
    }
    let mut version = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: a writable, sized OSVERSIONINFOW for the duration of the call.
    (unsafe { RtlGetVersion(&mut version) } >= 0).then_some(version.dwBuildNumber)
}

/// Windows has heaps of the card's memory that the processor writes by itself from this build on (11 24H2).
const ITSELF: u32 = 26080;
/// `D3D12GPUUploadHeapsOnUnsupportedOS` of `d3d12.h`: an older one has them for a program that asks, in its Developer Mode.
const ON_OLDER: GUID = GUID::from_u128(0x45dc51f3_767f_4588_b206_0baa2b16fbae);
/// An older Windows was asked and said no: its Developer Mode is off.
static REFUSED: AtomicBool = AtomicBool::new(false);

fn is_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// (Wine calls itself an older Windows.)
pub(super) fn on_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    // SAFETY: plain lookups in ntdll, always loaded.
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
    }
}

fn asks_windows(build: Option<u32>, wine: bool, switch: Option<&str>) -> bool {
    !wine && !is_off(switch) && build.is_some_and(|build| build < ITSELF)
}

/// Asks a Windows before 11 24H2 for memory of the card that the processor writes. Before the first device of a process: it takes those made earlier
/// away. NVIDIA's driver answers -104 on Windows 10 even with Resizable BAR on, so there this is the only way. (From Darner and Ememas07/tequila,
/// GPL-3.0-or-later.)
pub(crate) fn ask_windows() {
    let build = windows_build();
    if !asks_windows(build, on_wine(), std::env::var("LARP_UPLOAD_HEAPS_OPT_IN").ok().as_deref()) {
        return;
    }
    let build = build.unwrap_or_default();
    // SAFETY: one feature that takes no configuration, before there is a device.
    match unsafe { D3D12EnableExperimentalFeatures(1, &ON_OLDER, None, None) } {
        Ok(()) => tracing::info!("PC renderer: Windows build {build} was asked for GPU upload heaps, and agreed"),
        Err(why) => {
            REFUSED.store(true, Relaxed);
            tracing::warn!("PC renderer: Windows build {build} has GPU upload heaps only in Developer Mode, which is off ({why})");
        }
    }
}

/// What `LARP_PC_RENDER_GPU_UPLOAD` says: `0` as if Windows had no such heaps, `1` to take them whatever was found before ([`remember`]).
fn wanted(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" => Some(false),
        "1" | "on" => Some(true),
        _ => None,
    }
}

fn asked_for() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| wanted(std::env::var("LARP_PC_RENDER_GPU_UPLOAD").ok().as_deref()))
}

/// Where it is written down that Windows moves such heaps out of the card although there is room: one line, [`Pc::line`].
/// (In `cache` of the folder a host launcher named, if it did: `larp_core::user_dir`.)
fn note() -> Option<std::path::PathBuf> {
    note_in(larp_core::user_dir::folder("cache"), std::env::var_os("LOCALAPPDATA"))
}

fn note_in(named: Option<std::path::PathBuf>, local: Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    let windows = || local.filter(|dir| !dir.is_empty()).map(|dir| std::path::PathBuf::from(dir).join("larp"));
    named.or_else(windows).map(|dir| dir.join("upload-heaps-astray.txt"))
}

/// What that was found with. With another Windows, driver or card the heaps get their chance again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pc {
    build: u32,
    driver: u64,
    vendor: u32,
    card: u32,
}

impl Pc {
    fn of(device: &ID3D12Device) -> Option<Pc> {
        // SAFETY: plain queries on a live device and on the adapter it was made of.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(device.GetAdapterLuid()).ok()?;
            let said = adapter.GetDesc1().ok()?;
            let driver = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).ok()? as u64;
            Some(Pc { build: windows_build()?, driver, vendor: said.VendorId, card: said.DeviceId })
        }
    }

    fn line(&self) -> String {
        format!("1 {} {:016x} {:04x}:{:04x}", self.build, self.driver, self.vendor, self.card)
    }
}

/// Whether the note is about this device. It is read once: what is found during a game counts from the next start on.
fn astray(device: &ID3D12Device) -> bool {
    static NOTE: OnceLock<Option<String>> = OnceLock::new();
    static KNOWN: std::sync::Mutex<Option<(u64, bool)>> = std::sync::Mutex::new(None);
    let Some(note) = NOTE.get_or_init(|| std::fs::read_to_string(note()?).ok()) else { return false };
    // SAFETY: a plain query on a live device.
    let id = luid(unsafe { device.GetAdapterLuid() });
    let mut known = KNOWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match *known {
        Some((of, is)) if of == id => is,
        _ => known.insert((id, Pc::of(device).is_some_and(|pc| note.trim() == pc.line()))).1,
    }
}

/// Writes down that Windows moves this device's upload heaps out of the card although there is room. From the next start on their work is done by
/// copies ([`Upload::Staged`]).
#[allow(dead_code)] // (The renderer's: the launcher's build only reads it.)
pub(crate) fn remember(device: &ID3D12Device) -> Result<(), String> {
    let (file, pc) = note().zip(Pc::of(device)).ok_or("the PC or its folder for such notes is not known")?;
    let write = || {
        std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
        std::fs::write(&file, pc.line())
    };
    write().map_err(|e: std::io::Error| format!("{}: {e}", file.display()))
}

/// Whether that may be looked for: not if the player wants these heaps.
#[allow(dead_code)]
pub(crate) fn may_give_up() -> bool {
    asked_for() != Some(true)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WindowsUpload {
    Supported,
    Missing,
    QueryFailed(i32),
    Masked,
    /// Windows has them, and moves them out of the card although there is room ([`remember`]).
    Astray,
}

pub(crate) fn windows_upload(device: &ID3D12Device) -> WindowsUpload {
    if asked_for() == Some(false) {
        return WindowsUpload::Masked;
    }
    let mut said = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
    // SAFETY: the size and type match OPTIONS16.
    match unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS16, (&raw mut said).cast(), size_of_val(&said) as u32) } {
        Err(e) => WindowsUpload::QueryFailed(e.code().0),
        Ok(()) if said.GPUUploadHeapSupported.as_bool() => {
            if may_give_up() && astray(device) { WindowsUpload::Astray } else { WindowsUpload::Supported }
        }
        Ok(()) => WindowsUpload::Missing,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    OtherVendor,
    NotRequested,
    Driver(String),
    Status(i32),
    Small(u64),
}

fn visible(status: i32, bytes: u64) -> Result<u64, Refusal> {
    match status {
        0 if bytes > LITTLE => Ok(bytes),
        0 => Err(Refusal::Small(bytes)),
        code => Err(Refusal::Status(code)),
    }
}

/// Whether it is Resizable BAR that is not active: a Windows that has such memory by itself does not have it here, or NVIDIA's driver shows no more
/// of the card than the usual window. (An older Windows has it from neither, whatever the BIOS says.)
fn without_rebar(build: Option<u32>, windows: WindowsUpload, why: &Refusal) -> bool {
    matches!(windows, WindowsUpload::Missing) && (matches!(why, Refusal::Small(_)) || build.is_some_and(|build| build >= ITSELF))
}

/// What to do about it, for the player: it goes behind the card's name. (All of these name the last version with Classic, by which the launcher knows
/// to offer it: `rebar-notice.js`.)
fn turn_rebar_on(vendor: u32) -> String {
    let (see, card) = match vendor {
        NVIDIA => (
            "NVIDIA Control Panel, Help, System Information has to say \"Resizable BAR: Yes\"",
            " RTX 30 cards may need NVIDIA's firmware update for it as well, and RTX 20 cards and older do not have it.",
        ),
        0x1002 => ("AMD Software calls it Smart Access Memory and has to show it as on", " Radeon RX 5000 cards and older may not have it."),
        _ => ("the graphics driver's own program shows whether it is on", ""),
    };
    format!(
        "runs without Resizable BAR, and the Native version needs it. Turn it on in the BIOS: Resizable BAR and Above 4G Decoding on, CSM off. \
         Then look whether it works: {see}. If it is on in the BIOS and does not work, update the BIOS.{card} Until then Tequila 2.0.0-legacy still plays on this PC."
    )
}

/// The largest window on a card's memory that a card with more than this was found to have (64 GB of 72, issue 391). Windows and NVIDIA's driver
/// then refuse, as when there is none.
const LARGEST_WINDOW: u64 = 64 << 30;

/// Whether the card has more memory than such a window can show, and nothing says that Resizable BAR is off: the BIOS cannot help then.
fn larger_than_window(vendor: u32, vram: u64, why: &Refusal) -> bool {
    vendor == NVIDIA && vram > LARGEST_WINDOW && matches!(why, Refusal::Status(_))
}

/// What such a card is told: it goes behind the card's name.
fn window_too_small(vram: u64) -> String {
    format!(
        "has {} GiB of memory, and cards with more than {} GiB may show the processor only a part of it even with Resizable BAR on. Windows and the \
         driver then refuse what the Native version needs. If NVIDIA Control Panel, Help, System Information says \"Resizable BAR: Yes\", no BIOS \
         setting changes this. Tequila 2.0.0-legacy still plays on this PC.",
        vram >> 30,
        LARGEST_WINDOW >> 30
    )
}

/// What a card without such memory is told. `refused`: an older Windows was asked for it, and its Developer Mode is off.
fn diagnostic(build: Option<u32>, refused: bool, windows: WindowsUpload, why: Refusal) -> String {
    let mut text = String::new();
    match build {
        Some(build) if build < ITSELF && refused => text.push_str(&format!(
            "Windows build {build} (before 11 24H2) has GPU upload heaps only in Developer Mode: turn it on in Windows Settings, For developers, with Resizable BAR on in the BIOS. "
        )),
        Some(build) if build < ITSELF => text.push_str(&format!("Windows build {build} is below build {ITSELF} (11 24H2), which has GPU upload heaps by itself. ")),
        _ => {}
    }
    match windows {
        WindowsUpload::Missing => text.push_str("The device reports no GPU_UPLOAD support. "),
        WindowsUpload::QueryFailed(hr) => text.push_str(&format!("The GPU_UPLOAD feature query failed (OPTIONS16, {hr:#010x}). ")),
        WindowsUpload::Masked => text.push_str("GPU_UPLOAD is disabled by LARP_PC_RENDER_GPU_UPLOAD. "),
        WindowsUpload::Supported | WindowsUpload::Astray => unreachable!(),
    }
    match why {
        Refusal::OtherVendor => text.push_str("Check Resizable BAR in the BIOS and the graphics driver."),
        Refusal::NotRequested => text.push_str("NVIDIA's driver was not asked for it (LARP_CVV=0)."),
        Refusal::Driver(error) => text.push_str(&format!("NVIDIA's driver could not be asked for it ({error}).")),
        Refusal::Status(-104) => text.push_str("NVIDIA's driver does not offer it either: NVAPI_NOT_SUPPORTED (-104)."),
        Refusal::Status(code) => text.push_str(&format!("NVIDIA's driver does not offer it either: NvAPI_D3D12_QueryCpuVisibleVidmem returned {code}.")),
        Refusal::Small(bytes) => text.push_str(&format!("NVIDIA's driver shows only {} MiB of the card's memory (more than 256 MiB required): Resizable BAR is not active. It has to be on in the BIOS, and the card's own firmware has to support it.", bytes >> 20)),
    }
    text.push_str(" Tequila 2.0.0-legacy still plays on this PC.");
    text
}

const QUERY: u32 = 0x2632_2bc3;
const CREATE_HEAP: u32 = 0x924b_e9d6;
/// A card shows as much without Resizable BAR.
const LITTLE: u64 = 256 << 20;

/// `NV_HEAP_PARAMS_V1`.
#[repr(C)]
pub(crate) struct Params {
    pub(crate) version: u32,
    pub(crate) flags: u32,
}

pub(crate) const VERSION: u32 = size_of::<Params>() as u32 | 1 << 16;
const _: () = assert!(VERSION == 0x0001_0008);

type Query = unsafe extern "C" fn(*mut c_void, *mut u64, *mut u64) -> i32;
pub(crate) type CreateHeap = unsafe extern "C" fn(*mut c_void, *const D3D12_HEAP_DESC, *const Params, *const GUID, *mut *mut c_void) -> i32;

/// Keep the module loaded, but only resolve the creator after a successful query.
pub(crate) fn seen(device: &ID3D12Device) -> Result<(u64, CreateHeap), Refusal> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    type InterfaceFn = unsafe extern "C" fn(u32) -> *const c_void;
    type Initialize = unsafe extern "C" fn() -> i32;
    // SAFETY: the system DLL stays loaded. The entry point IDs and signatures
    // come from nvapi_interface.h and nvapi.h. Check every address before use.
    unsafe {
        let dll = LoadLibraryExW(windows_sys::w!("nvapi64.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if dll.is_null() {
            return Err(Refusal::Driver(format!("nvapi64.dll: {}", std::io::Error::last_os_error())));
        }
        let get = GetProcAddress(dll, c"nvapi_QueryInterface".as_ptr().cast()).ok_or_else(|| Refusal::Driver("no nvapi_QueryInterface".into()))?;
        let get = std::mem::transmute::<unsafe extern "system" fn() -> isize, InterfaceFn>(get);
        let init = get(0x0150_e828);
        if init.is_null() {
            return Err(Refusal::Driver("no NvAPI_Initialize".into()));
        }
        let status = std::mem::transmute::<*const c_void, Initialize>(init)();
        if status != 0 {
            return Err(Refusal::Driver(format!("NvAPI_Initialize returned {status}")));
        }
        let query = get(QUERY);
        if query.is_null() {
            return Err(Refusal::Driver("no NvAPI_D3D12_QueryCpuVisibleVidmem".into()));
        }
        let query = std::mem::transmute::<*const c_void, Query>(query);
        let (mut all, mut free) = (0, 0);
        let status = query(device.as_raw(), &mut all, &mut free);
        let bytes = visible(status, all)?;
        let create = get(CREATE_HEAP);
        if create.is_null() {
            return Err(Refusal::Driver("no NvAPI_D3D12_CreateHeap2".into()));
        }
        Ok((bytes, std::mem::transmute::<*const c_void, CreateHeap>(create)))
    }
}

pub(crate) enum Upload {
    Windows,
    Nvidia((u64, CreateHeap)),
    Shared,
    /// As with `Shared`, but nobody asked: the card's own memory in place did not stay on the card.
    Staged,
}

impl Upload {
    pub(crate) fn description(&self) -> String {
        match self {
            Self::Windows => "Windows GPU_UPLOAD".into(),
            Self::Nvidia((bytes, _)) => format!("NVIDIA CPU-visible VRAM ({} MiB)", bytes >> 20),
            Self::Shared => "shared system memory (very slow, asked for with LARP_PC_RENDER_SHARED=1)".into(),
            Self::Staged => "copies to its own memory, as Windows moved GPU upload heaps out of it before (LARP_PC_RENDER_GPU_UPLOAD=1 takes them all the same)".into(),
        }
    }
}

// L0 fallback from Ememas07/tequila (GPL-3.0-or-later). Both adapter probes use this policy. Players who got it unasked had 7 to 15 frames a second,
// far less than in Classic, so it has to be asked for.
fn shared_fallback_allowed(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

pub(crate) fn shared() -> bool {
    static SHARED: OnceLock<bool> = OnceLock::new();
    *SHARED.get_or_init(|| shared_fallback_allowed(std::env::var("LARP_PC_RENDER_SHARED").ok().as_deref()))
}

/// Whether NVIDIA's driver may be asked where Windows has none. It is, unless `LARP_CVV` says no: a card is not to be refused that would do.
pub(crate) fn driver_allowed(value: Option<&str>) -> bool {
    !is_off(value)
}

fn probe(windows: WindowsUpload, vendor: u32, asked: bool, query: impl FnOnce() -> Result<(u64, CreateHeap), Refusal>) -> Result<Upload, Refusal> {
    if windows == WindowsUpload::Supported {
        return Ok(Upload::Windows);
    }
    // (Not NVIDIA's heaps either: Windows manages those too.)
    if windows == WindowsUpload::Astray {
        return Ok(Upload::Staged);
    }
    if vendor != NVIDIA {
        return Err(Refusal::OtherVendor);
    }
    if !asked {
        return Err(Refusal::NotRequested);
    }
    query().map(Upload::Nvidia)
}

/// Why a card has no such memory, and whether that is for want of Resizable BAR.
struct NoUpload {
    rebar: bool,
    /// The card may have more memory than its window shows ([`larger_than_window`]).
    larger: bool,
    why: String,
}

fn upload(device: &ID3D12Device, desc: &DXGI_ADAPTER_DESC1, asked: bool) -> Result<Upload, NoUpload> {
    let vendor = desc.VendorId;
    let windows = windows_upload(device);
    match probe(windows, vendor, asked, || seen(device)) {
        Ok(method) => Ok(method),
        Err(why) => {
            let rebar = without_rebar(windows_build(), windows, &why);
            let larger = larger_than_window(vendor, desc.DedicatedVideoMemory as u64, &why);
            let why = diagnostic(windows_build(), REFUSED.load(Relaxed), windows, why);
            if shared() {
                tracing::warn!("PC renderer: {why} Drawing out of shared system memory, which is very slow (LARP_PC_RENDER_SHARED=1)");
                Ok(Upload::Shared)
            } else {
                Err(NoUpload { rebar, larger, why })
            }
        }
    }
}

/// Preflight and both renderer modes apply exactly the same requirements. Never
/// accept a redirected device or publish a creator from a rejected candidate.
pub(crate) fn check(device: &ID3D12Device, desc: &DXGI_ADAPTER_DESC1, asked: bool) -> Result<(Can, Upload), String> {
    let expected = luid(desc.AdapterLuid);
    // SAFETY: a plain query on the device created for this adapter.
    let actual = luid(unsafe { device.GetAdapterLuid() });
    if expected != actual {
        return Err(format!("Direct3D opened LUID {actual:016x} instead of the selected LUID {expected:016x}"));
    }
    let upload = upload(device, desc, asked);
    let can = Can::of(device, upload.is_ok());
    let lacks = can.lacks();
    if !lacks.is_empty() {
        return Err(match upload {
            // (The rest is for a report of a fault.)
            Err(no) if no.rebar && no.larger && lacks.len() == 1 => format!("{} [{}]", window_too_small(desc.DedicatedVideoMemory as u64), no.why),
            Err(no) if no.rebar && lacks.len() == 1 => format!("{} [{}]", turn_rebar_on(desc.VendorId), no.why),
            Err(no) => format!("lacks {}. {}", lacks.join(", "), no.why),
            Ok(_) => format!("lacks {}", lacks.join(", ")),
        });
    }
    Ok((can, upload.map_err(|no| no.why)?))
}

/// What this renderer cannot do without, as far as a device says it can.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Can {
    /// Shader models, 0x66 and so on; the tiers of the rest.
    model: i32,
    binding: i32,
    tiles: i32,
    mesh: i32,
    rays: i32,
    barriers: bool,
    in_place: bool,
}

/// What the device says about one group of what it can; noughts if it does not know the group.
///
/// # Safety
/// `T` is the structure for `group`.
unsafe fn asked<T: Default>(device: &ID3D12Device, group: D3D12_FEATURE) -> T {
    let mut said = T::default();
    // SAFETY: the caller's: a structure of the size the query writes.
    let known = unsafe { device.CheckFeatureSupport(group, (&raw mut said).cast(), size_of::<T>() as u32) }.is_ok();
    if known { said } else { T::default() }
}

impl Can {
    pub(crate) fn of(device: &ID3D12Device, in_place: bool) -> Can {
        // (This one says how much of what it is asked for there is.)
        let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
        // SAFETY: plain queries, each with the structure it is for.
        unsafe {
            let known = device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32).is_ok();
            let plain: D3D12_FEATURE_DATA_D3D12_OPTIONS = asked(device, D3D12_FEATURE_D3D12_OPTIONS);
            Can {
                model: if known { model.HighestShaderModel.0 } else { 0 },
                binding: plain.ResourceBindingTier.0,
                tiles: plain.TiledResourcesTier.0,
                mesh: asked::<D3D12_FEATURE_DATA_D3D12_OPTIONS7>(device, D3D12_FEATURE_D3D12_OPTIONS7).MeshShaderTier.0,
                rays: asked::<D3D12_FEATURE_DATA_D3D12_OPTIONS5>(device, D3D12_FEATURE_D3D12_OPTIONS5).RaytracingTier.0,
                barriers: asked::<D3D12_FEATURE_DATA_D3D12_OPTIONS12>(device, D3D12_FEATURE_D3D12_OPTIONS12).EnhancedBarriersSupported.as_bool(),
                in_place,
            }
        }
    }

    // Darner f45d664 (GPL-3.0-or-later). The launcher and renderer share this probe.
    pub(crate) fn traces(&self) -> bool {
        self.rays >= D3D12_RAYTRACING_TIER_1_1.0
    }

    pub(crate) fn lacks(&self) -> Vec<&'static str> {
        [
            (self.model >= D3D_SHADER_MODEL_6_6.0, "programs of shader model 6.6"),
            (self.binding >= D3D12_RESOURCE_BINDING_TIER_3.0, "room for a million views at once (resource binding tier 3)"),
            (self.tiles >= D3D12_TILED_RESOURCES_TIER_2.0, "memory filled in piece by piece (tiled resources tier 2)"),
            (self.mesh >= D3D12_MESH_SHADER_TIER_1.0, "mesh shaders"),
            (self.barriers, "enhanced barriers"),
            (self.in_place, "memory the processor writes in place (GPU upload heaps)"),
        ]
        .into_iter()
        .filter(|(can, _)| !can)
        .map(|(_, what)| what)
        .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_note_is_where_a_host_launcher_wants_it() {
        let at = |dir: &str| Some(std::path::Path::new(dir).join("upload-heaps-astray.txt"));
        assert_eq!(note_in(Some("own".into()), Some("local".into())), at("own"));
        assert_eq!(note_in(None, Some("local".into())), at("local/larp"));
        assert_eq!((note_in(None, Some("".into())), note_in(None, None)), (None, None));
    }

    pub(crate) fn adapter(name: &str, vendor: u32, vram: usize, shared: usize, id: u64) -> ((), DXGI_ADAPTER_DESC1) {
        let mut desc = DXGI_ADAPTER_DESC1 {
            VendorId: vendor,
            DedicatedVideoMemory: vram,
            SharedSystemMemory: shared,
            ..Default::default()
        };
        desc.AdapterLuid.LowPart = id as u32;
        desc.AdapterLuid.HighPart = (id >> 32) as i32;
        for (dst, c) in desc.Description.iter_mut().zip(name.encode_utf16()) {
            *dst = c;
        }
        ((), desc)
    }

    #[test]
    fn shared_memory_has_to_be_asked_for() {
        for value in [None, Some(""), Some("0"), Some(" off "), Some("FALSE"), Some("No"), Some("x")] {
            assert!(!shared_fallback_allowed(value), "{value:?}");
        }
        for on in ["1", " on ", "TRUE", "Yes"] {
            assert!(shared_fallback_allowed(Some(on)), "{on:?}");
        }
    }

    #[test]
    fn the_driver_is_asked_unless_the_player_says_no() {
        assert!([None, Some(""), Some("1"), Some("on")].into_iter().all(driver_allowed));
        assert!(!["0", " OFF ", "false", "no"].into_iter().any(|v| driver_allowed(Some(v))));
    }

    #[test]
    fn only_a_windows_without_such_heaps_is_asked_for_them() {
        assert!([19045, 22631, ITSELF - 1].iter().all(|&build| asks_windows(Some(build), false, None)));
        assert!([Some(ITSELF), Some(26300), None].iter().all(|&build| !asks_windows(build, false, None)));
        assert!(!asks_windows(Some(19045), true, None) && !asks_windows(Some(19045), false, Some("0")));
        assert_eq!(format!("{ON_OLDER:?}"), "45DC51F3-767F-4588-B206-0BAA2B16FBAE");
        assert!(!on_wine());
    }

    #[test]
    fn a_card_that_is_not_enough_is_told_all_it_lacks() {
        assert_eq!(Can::default().lacks().len(), 6);
        let enough = Can { model: 0x66, binding: 3, tiles: 2, mesh: 10, rays: 11, barriers: true, in_place: true };
        assert_eq!(enough.lacks(), Vec::<&str>::new());
        assert!(enough.traces());
        for rays in [0, 10] {
            let card = Can { rays, ..enough };
            assert!(card.lacks().is_empty() && !card.traces());
        }
        assert_eq!(Can { mesh: 0, in_place: false, ..enough }.lacks().iter().map(|l| &l[..6]).collect::<Vec<_>>(), ["mesh s", "memory"]);
    }

    #[test]
    fn opt_in_and_adapter_use_the_last_valid_entry_and_explicit_overrides() {
        assert_eq!(options("", None, None), Options::default());
        let text = "\u{feff}nvapi_cvv = On ; opt in\r\nadapter = #2 # second\r\nnvapi_cvv = invalid\nadapter = 99";
        assert_eq!(options(text, None, None), Options { cvv: true, adapter: Some(2) });
        assert_eq!(options(text, Some("garbage"), Some("bad")), options(text, None, None));
        assert_eq!(options(text, Some(" NO "), Some("#1")), Options { cvv: false, adapter: Some(1) });
        assert_eq!(options(&format!("{text}\nnvapi_cvv=default\nadapter=default"), None, None), Options::default());
        for yes in ["true", " YeS ", "ON", "1", "1.0"] {
            assert!(options("nvapi_cvv = off", Some(yes), None).cvv);
        }
        for no in ["false", " No ", "OFF", "0", "0.0"] {
            assert!(!options("nvapi_cvv = on", Some(no), None).cvv);
        }
        assert!(options("nvapi_cvv=1 # yes", Some(""), None).cvv);
        assert!(!options("nvapi_cvv=on\nnvapi_cvv=0", None, None).cvv);
        assert!(!options("; nvapi_cvv=on\n# nvapi_cvv = on\nnvapi_cvv=maybe", None, None).cvv);
    }

    #[test]
    fn only_opted_in_nvidia_without_windows_support_queries_the_driver() {
        let never = || panic!("unexpected NVAPI query");
        for on in [false, true] {
            assert!(matches!(probe(WindowsUpload::Supported, NVIDIA, on, never), Ok(Upload::Windows)));
            assert!(matches!(probe(WindowsUpload::Missing, 0x1002, on, never), Err(Refusal::OtherVendor)));
        }
        assert!(matches!(probe(WindowsUpload::Missing, NVIDIA, false, never), Err(Refusal::NotRequested)));
        for windows in [WindowsUpload::Missing, WindowsUpload::Masked, WindowsUpload::QueryFailed(-1)] {
            let result = probe(windows, NVIDIA, true, || Err(Refusal::Status(-104)));
            assert!(matches!(result, Err(Refusal::Status(-104))));
        }
    }

    #[test]
    fn heaps_that_go_astray_are_replaced_by_copies_without_asking_the_driver() {
        for vendor in [NVIDIA, 0x1002] {
            assert!(matches!(probe(WindowsUpload::Astray, vendor, true, || panic!("unexpected NVAPI query")), Ok(Upload::Staged)));
        }
    }

    #[test]
    fn the_heaps_can_be_forced_on_and_off() {
        assert!([None, Some(""), Some("x")].into_iter().all(|v| wanted(v).is_none()));
        assert!([" 0 ", "off", "OFF"].into_iter().all(|v| wanted(Some(v)) == Some(false)));
        assert!(["1", " On "].into_iter().all(|v| wanted(Some(v)) == Some(true)));
    }

    #[test]
    fn the_note_is_for_one_windows_driver_and_card() {
        let pc = Pc { build: 29728, driver: 0x0020_0000_0010_0863, vendor: NVIDIA, card: 0x2c58 };
        assert_eq!(pc.line(), "1 29728 0020000000100863 10de:2c58");
        for other in [Pc { build: 29800, ..pc }, Pc { driver: pc.driver + 1, ..pc }, Pc { card: 0x2c59, ..pc }] {
            assert_ne!(pc.line(), other.line());
        }
    }

    #[test]
    fn a_refused_query_or_small_aperture_cannot_supply_a_creator() {
        assert_eq!(visible(-104, 12 << 30), Err(Refusal::Status(-104)));
        for bytes in [0, 200 << 20, 256 << 20] {
            assert_eq!(visible(0, bytes), Err(Refusal::Small(bytes)));
        }
        for bytes in [LITTLE + 1, 12 << 30] {
            assert_eq!(visible(0, bytes), Ok(bytes));
        }
    }

    #[test]
    fn windows_build_and_nvapi_status_are_independent() {
        let of = |build, windows, why| diagnostic(build, false, windows, why);
        let why = of(Some(19045), WindowsUpload::Missing, Refusal::Status(-104));
        assert!(why.contains("Windows build 19045 is below build 26080"));
        assert!(why.contains("NVAPI_NOT_SUPPORTED (-104)") && why.contains("2.0.0-legacy"));
        assert!(!why.contains("Resizable BAR") && !why.contains("Developer Mode"));
        let mode = diagnostic(Some(19045), true, WindowsUpload::Missing, Refusal::Status(-104));
        assert!(mode.contains("Windows build 19045") && mode.contains("Developer Mode") && mode.contains("Resizable BAR"));
        let off = of(Some(19045), WindowsUpload::Missing, Refusal::NotRequested);
        assert!(off.contains("19045") && off.contains("not asked") && off.contains("LARP_CVV=0"));
        assert!(!off.contains("-104"));
        for build in [None, Some(26080), Some(26300)] {
            let failed = of(build, WindowsUpload::QueryFailed(0x80070057_u32 as i32), Refusal::Status(-5));
            assert!(failed.contains("query failed") && failed.contains("0x80070057") && failed.contains("-5"));
            assert!(!failed.contains("below") && !failed.contains("-104"));
            let little = of(build, WindowsUpload::Missing, Refusal::Small(LITTLE));
            assert!(little.contains("256 MiB") && little.contains("BIOS") && little.contains("Resizable BAR"));
            assert!(!little.contains("query failed"));
        }
        let other = of(Some(26100), WindowsUpload::Missing, Refusal::OtherVendor);
        assert!(!other.contains("NVIDIA") && !other.contains("LARP_CVV"));
        let masked = of(None, WindowsUpload::Masked, Refusal::Driver("no entry point".into()));
        assert!(masked.contains("LARP_PC_RENDER_GPU_UPLOAD") && masked.contains("no entry point"));
        assert!(windows_build().is_some_and(|build| build > 0));
    }

    #[test]
    fn a_player_without_resizable_bar_is_told_what_to_do() {
        use WindowsUpload::*;
        // (As in the reports: an RTX 4060 on Windows 26300, and an RTX 3070 whose driver shows 224 MiB.)
        assert!(without_rebar(Some(26300), Missing, &Refusal::Status(-104)));
        assert!(without_rebar(Some(19045), Missing, &Refusal::Small(224 << 20)));
        assert!(without_rebar(Some(26100), Missing, &Refusal::OtherVendor));
        // An older Windows may be the reason, and the switches are the player's own.
        assert!(!without_rebar(Some(19045), Missing, &Refusal::Status(-104)) && !without_rebar(None, Missing, &Refusal::Status(-104)));
        assert!(!without_rebar(Some(26300), Masked, &Refusal::Status(-104)) && !without_rebar(Some(26300), QueryFailed(-1), &Refusal::Status(-104)));
        let text = turn_rebar_on(NVIDIA);
        assert!(["BIOS", "Above 4G Decoding", "Resizable BAR: Yes", "RTX 20", "2.0.0-legacy"].iter().all(|part| text.contains(part)));
        // One line: the launcher takes the reason from a line of the log.
        assert!([NVIDIA, 0x1002, 0x8086].iter().all(|&vendor| !turn_rebar_on(vendor).contains(['\n', '\r'])));
        assert!(!turn_rebar_on(0x1002).contains("NVIDIA"));
    }

    #[test]
    fn a_card_larger_than_its_window_is_not_sent_to_the_bios() {
        let no = Refusal::Status(-104);
        // (An RTX PRO 5000 says 72412 MiB.)
        let large = 72412 << 20;
        assert!(larger_than_window(NVIDIA, large, &no) && larger_than_window(NVIDIA, 96 << 30, &no));
        assert!(!larger_than_window(NVIDIA, 64 << 30, &no) && !larger_than_window(NVIDIA, 8 << 30, &no) && !larger_than_window(NVIDIA, 0, &no));
        // The driver shows the usual 256 MiB: Resizable BAR is off on a large card too.
        assert!(!larger_than_window(NVIDIA, large, &Refusal::Small(LITTLE)) && !larger_than_window(NVIDIA, large, &Refusal::NotRequested));
        assert!(!larger_than_window(0x1002, large, &no));
        let text = window_too_small(large);
        assert!(text.contains("70 GiB") && text.contains("64 GiB") && text.contains("Resizable BAR: Yes") && text.contains("2.0.0-legacy"), "{text}");
        assert!(!text.contains("Turn it on") && !text.contains(['\n', '\r']), "{text}");
    }

    #[test]
    fn windows_order_decides_between_dedicated_cards() {
        let card = |name, vendor, vram, id| adapter(name, vendor, vram, 64 << 30, id);
        let amd = 0x1002;
        let cards = [
            card("NVIDIA GeForce RTX 5080", NVIDIA, 16 << 30, 1),
            card("NVIDIA GeForce RTX 3090", NVIDIA, 24 << 30, 2),
            card("AMD Radeon(TM) Graphics", amd, 485 << 20, 3),
        ];
        assert_eq!(order(&cards, None, None).unwrap(), [0, 1, 2]);
        let turned = [cards[1], cards[0], cards[2]];
        assert_eq!(order(&turned, None, None).unwrap(), [0, 1, 2]);
        // An integrated one still comes last, also where Windows has it first and it was given much memory.
        let large = card("AMD Radeon(TM) 780M", amd, 16 << 30, 4);
        assert_eq!(order(&[large, cards[2], cards[0], cards[1]], None, None).unwrap(), [2, 3, 0, 1]);
        // The number chosen in the menu goes before all of it.
        assert_eq!(order(&cards, Some(2), None).unwrap(), [1, 0, 2]);
    }

    #[test]
    fn the_selected_luid_survives_reordering_and_duplicate_model_names() {
        let id = luid(windows::Win32::Foundation::LUID { HighPart: -2, LowPart: 0x1234 });
        assert_eq!(format!("{id:016x}"), "fffffffe00001234");
        assert_eq!(parse_luid("FFFFFFFE00001234"), Ok(id));
        for bad in ["", "#2", "1", "000000000000000g", "+000000000000001", "00000000000000000"] {
            assert!(parse_luid(bad).is_err());
        }
        let card = |name, vram, id| adapter(name, NVIDIA, vram, 0, id);
        let mut cards = [card("integrated", 128 << 20, 1), card("RTX", 8 << 30, 2), card("RTX", 8 << 30, id), card("other", 4 << 30, 4)];
        assert_eq!(order(&cards, None, None).unwrap(), [1, 2, 3, 0]);
        assert_eq!(order(&cards, Some(2), None).unwrap(), [3, 1, 2, 0]);
        assert_eq!(order(&cards, Some(2), Some(id)).unwrap(), [2]);
        assert!(order(&cards, Some(1), Some(42)).unwrap_err().contains("no longer available"));
        // A preferred adapter that cannot draw must leave capable alternatives in the search.
        let capable = [false, false, true, false];
        let winner = order(&cards, Some(2), None).unwrap().into_iter().find(|&i| capable[i]);
        assert_eq!(winner.map(|i| luid(cards[i].1.AdapterLuid)), Some(id));
        cards.swap(1, 2);
        assert_eq!(order(&cards, Some(2), Some(id)).unwrap(), [1]);
    }
}
