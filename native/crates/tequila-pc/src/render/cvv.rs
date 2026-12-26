//! Memory of the card's that the processor writes in place, by NVIDIA's driver: for its cards of which Windows says they have none.
//!
//! Windows offers such heaps (`GPU_UPLOAD`) from Windows 11 24H2 on, and not for every card, however much of the card's memory the processor can
//! reach. NVIDIA's driver makes them where Windows does not (`NvAPI_D3D12_CreateHeap2`), and says how much there is
//! (`NvAPI_D3D12_QueryCpuVisibleVidmem`). It is asked if the player says so (`nvapi_cvv = on`), and only where Windows has none: without either there
//! is no renderer. With Resizable BAR off a card shows up to 256 MiB, which is not enough. From Darner's `nvapi.rs` (GPL-3.0-or-later).
//!
//! Where there is neither (Resizable BAR is off, or an older Windows with a card of another maker), ordinary memory that the card reads over the bus
//! stands in automatically (slower the more of it a frame reads). `LARP_PC_RENDER_SHARED=0` turns that fallback off (so the classic version draws instead).
//! A heap that NVIDIA's driver refuses comes from ordinary memory as well. (After `space.rs` of LarpSandwich Native by MochaMishu, GPL-3.0-or-later, where
//! it is what every such card gets.)
//!
//! `LARP_PC_RENDER_GPU_UPLOAD=0` does as if Windows had none, to try this on a card that has both. `LARP_CVV=0` skips NVIDIA's driver path.
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, Interface};

use super::driver_profile::{Driver, NVIDIA};

const QUERY: u32 = 0x2632_2bc3;
const CREATE_HEAP: u32 = 0x924b_e9d6;
/// `NV_D3D12_HEAP_FLAG_CPUVISIBLE_VIDMEM`.
const SEEN: u32 = 1;
/// A card shows as much without Resizable BAR.
const LITTLE: u64 = 256 << 20;

/// `NV_HEAP_PARAMS_V1`.
#[repr(C)]
struct Params {
    version: u32,
    flags: u32,
}

const VERSION: u32 = size_of::<Params>() as u32 | 1 << 16;
const _: () = assert!(VERSION == 0x0001_0008);

type Query = unsafe extern "C" fn(*mut c_void, *mut u64, *mut u64) -> i32;
type CreateHeap = unsafe extern "C" fn(*mut c_void, *const D3D12_HEAP_DESC, *const Params, *const GUID, *mut *mut c_void) -> i32;

static ASKED: AtomicBool = AtomicBool::new(false);
/// True once we actually fell back to `L0` ordinary system memory (ReBAR off or CVV exhausted).
static USING_SHARED: AtomicBool = AtomicBool::new(false);
/// How heaps are made, once a card gets them this way.
static MAKES: OnceLock<CreateHeap> = OnceLock::new();

/// Whether the renderer has placed any GPU-upload heap in `L0` shared system memory.
pub(super) fn using_shared_fallback() -> bool {
    USING_SHARED.load(Relaxed)
}

/// What the setting says. Before the card is chosen.
pub(crate) fn ask(on: bool) {
    ASKED.store(on, Relaxed);
}

fn env_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn shared_enabled_from(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn nvapi_allowed_from(env_cvv: Option<&str>, _asked: bool) -> bool {
    !env_off(env_cvv)
}

/// Whether ordinary memory may stand in where there is none of the card's (opt-in via `LARP_PC_RENDER_SHARED=1`).
fn shared() -> bool {
    static SHARED: OnceLock<bool> = OnceLock::new();
    *SHARED.get_or_init(|| shared_enabled_from(std::env::var("LARP_PC_RENDER_SHARED").ok().as_deref()))
}

/// What Windows says of such heaps on this card.
pub(super) fn by_windows(device: &ID3D12Device) -> bool {
    static TAKEN: OnceLock<bool> = OnceLock::new();
    if *TAKEN.get_or_init(|| std::env::var("LARP_PC_RENDER_GPU_UPLOAD").is_ok_and(|v| matches!(v.trim(), "0" | "off"))) {
        return false;
    }
    let mut said = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
    // SAFETY: a plain query into our own structure.
    let known = unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS16, (&raw mut said).cast(), size_of_val(&said) as u32) };
    known.is_ok() && said.GPUUploadHeapSupported.as_bool()
}

/// Whether the processor can write this card's memory in place: by Windows, or by its driver if it is NVIDIA's.
pub(super) fn there(device: &ID3D12Device, vendor: u32) -> bool {
    if by_windows(device) {
        if ASKED.load(Relaxed) {
            tracing::info!("nvapi_cvv: not needed, Windows has memory of this card the processor writes in place");
        }
        return true;
    }
    if by_driver(device, vendor) {
        return true;
    }
    if shared() {
        USING_SHARED.store(true, Relaxed);
        tracing::warn!("PC renderer: Resizable BAR is OFF — running Native on L0 shared system memory fallback (LARP_PC_RENDER_SHARED=1); expect severe performance loss (10-15 FPS). Enable Resizable BAR in BIOS or unset LARP_PC_RENDER_SHARED to use Classic.");
        true
    } else {
        tracing::warn!("PC renderer: Resizable BAR is OFF (processor cannot write VRAM in place); Native renderer will fall back to Classic for better performance. Enable Resizable BAR in BIOS (or set LARP_PC_RENDER_SHARED=1 to force slow L0 fallback).");
        false
    }
}

fn by_driver(device: &ID3D12Device, vendor: u32) -> bool {
    if vendor != NVIDIA || !nvapi_allowed_from(std::env::var("LARP_CVV").ok().as_deref(), ASKED.load(Relaxed)) {
        return false;
    }
    match seen(device) {
        Ok(all) if enough(all) => {
            tracing::info!("nvapi_cvv: on: memory of the card the processor writes in place comes from NVIDIA's driver, which shows {} MiB of it", all >> 20);
            true
        }
        Ok(all) => {
            tracing::warn!("nvapi_cvv: of no use: the processor sees {} MiB of the card's memory (Resizable BAR is off); will use ordinary memory fallback if enabled", all >> 20);
            false
        }
        Err(why) => {
            tracing::warn!("nvapi_cvv: of no use: {why}; will use ordinary memory fallback if enabled");
            false
        }
    }
}

/// Whether heaps actually live in the card's own memory (via Windows `GPU_UPLOAD` or NVAPI CVV), not the `L0` ordinary memory fallback.
pub(super) fn on_card(device: &ID3D12Device) -> bool {
    MAKES.get().is_some() || by_windows(device)
}

/// Whether heaps can be had, by whichever way the card was chosen with.
pub(super) fn has(device: &ID3D12Device) -> bool {
    on_card(device) || shared()
}

/// For tests: with `LARP_PC_RENDER_GPU_UPLOAD=0` all of them try the driver's.
#[cfg(test)]
pub(super) fn tried(device: &ID3D12Device) {
    if !by_windows(device) {
        let _ = seen(device).inspect_err(|why| println!("nothing of the driver's: {why}"));
    }
}

fn enough(all: u64) -> bool {
    all > LITTLE
}

/// What a player whose card has none of it could do.
pub(super) fn advice(vendor: u32) -> &'static str {
    if vendor == NVIDIA && !ASKED.load(Relaxed) { "; if it is on, `nvapi_cvv = on` in settings.ini gets it from NVIDIA's driver" } else { "" }
}

/// How much of the card's memory the driver shows the processor. From here on it can make heaps of it.
fn seen(device: &ID3D12Device) -> Result<u64, String> {
    let driver = Driver::load().map_err(|e| e.0)?;
    // SAFETY: the functions' numbers and types from NVIDIA's header; a live device and two places for the answers.
    unsafe {
        let query: Query = driver.get(QUERY).map_err(|e| e.0)?;
        let makes: CreateHeap = driver.get(CREATE_HEAP).map_err(|e| e.0)?;
        let (mut all, mut free) = (0, 0);
        match query(device.as_raw(), &mut all, &mut free) {
            0 => {
                if enough(all) {
                    let _ = MAKES.set(makes);
                }
                Ok(all)
            }
            said => Err(format!("NvAPI_D3D12_QueryCpuVisibleVidmem: {said}")),
        }
    }
}

/// Ordinary memory that the processor writes in place and the card reads.
const BESIDE: D3D12_HEAP_PROPERTIES = D3D12_HEAP_PROPERTIES {
    Type: D3D12_HEAP_TYPE_CUSTOM,
    CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE,
    MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
    CreationNodeMask: 0,
    VisibleNodeMask: 0,
};

fn windows_own(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<ID3D12Heap, String> {
    let mut heap = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateHeap(desc, &mut heap) }.map_err(crate::d3d::err("a heap"))?;
    heap.ok_or_else(|| "no heap".into())
}

/// A heap for buffers in memory of the card's that the processor writes in place, together with
/// whether the heap actually lives in local VRAM (`true`) or fell back to `L0` ordinary memory (`false`).
pub(super) fn heap_with_locality(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<(ID3D12Heap, bool), String> {
    if by_windows(device) {
        return windows_own(device, desc).map(|h| (h, true));
    }
    let desc = D3D12_HEAP_DESC { Properties: BESIDE, ..*desc };
    let Some(makes) = MAKES.get() else {
        if shared() {
            USING_SHARED.store(true, Relaxed);
            return windows_own(device, &desc).map(|h| (h, false));
        }
        return Err("the processor cannot write this card's memory in place (resizable BAR is off)".into());
    };
    match by_nvidia(*makes, device, &desc) {
        Ok(heap) => Ok((heap, true)),
        Err(why) => {
            // (What the processor sees of the card may be used up. The game goes on, slower.)
            static SAID: AtomicUsize = AtomicUsize::new(0);
            if SAID.fetch_add(1, Relaxed) < 8 {
                tracing::warn!("PC renderer: {why}: {} MiB of ordinary memory instead", desc.SizeInBytes >> 20);
            }
            USING_SHARED.store(true, Relaxed);
            windows_own(device, &desc).map(|h| (h, false))
        }
    }
}

/// A heap for buffers in memory of the card's that the processor writes in place: `desc` is one of Windows' own kind.
pub(super) fn heap(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<ID3D12Heap, String> {
    heap_with_locality(device, desc).map(|(h, _)| h)
}

/// `desc` is of [`BESIDE`]: the flag is what makes it the card's.
fn by_nvidia(makes: CreateHeap, device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<ID3D12Heap, String> {
    let params = Params { version: VERSION, flags: SEEN };
    let mut made = std::ptr::null_mut();
    // SAFETY: a live device and descriptions that live for the call; what comes back is a heap that is ours.
    unsafe {
        match makes(device.as_raw(), desc, &params, &ID3D12Heap::IID, &mut made) {
            0 if !made.is_null() => Ok(ID3D12Heap::from_raw(made)),
            said => Err(format!("a heap by NvAPI_D3D12_CreateHeap2: {said}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::Gpu;
    use super::*;

    #[test]
    fn as_much_as_without_resizable_bar_is_too_little() {
        assert_eq!([0, 256 << 20, (256 << 20) + 1, 12 << 30].map(enough), [false, false, true, true]);
    }

    #[test]
    fn shared_fallback_is_opt_in() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("OFF"), Some("false"), Some("no"), Some(" 0 ")] {
            assert!(!shared_enabled_from(off), "expected off for {off:?}");
        }
        for on in ["1", "on", "ON", "true", "yes", " 1 ", " True "] {
            assert!(shared_enabled_from(Some(on)), "expected on for {on:?}");
        }
    }

    #[test]
    fn nvapi_is_tried_unless_explicitly_disabled() {
        assert!(nvapi_allowed_from(None, false));
        assert!(nvapi_allowed_from(Some("1"), false));
        assert!(nvapi_allowed_from(Some(""), true));
        for off in ["0", "off", "false", "no"] {
            assert!(!nvapi_allowed_from(Some(off), true), "expected off for {off:?}");
        }
    }

    /// Ordinary memory in a heap of the kind that stands in for the card's: written by the processor at its mapping, copied by the card.
    #[test]
    fn ordinary_memory_can_stand_in_for_the_cards() {
        let Some(gpu) = Gpu::get() else { return };
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: 1 << 20,
            Properties: BESIDE,
            Alignment: D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT.into(),
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
        };
        extern "C" fn refuses(_: *mut c_void, _: *const D3D12_HEAP_DESC, _: *const Params, _: *const GUID, _: *mut *mut c_void) -> i32 {
            -5
        }
        let refuses: CreateHeap = refuses;
        assert!(by_nvidia(refuses, &gpu.device, &desc).unwrap_err().contains("-5"));
        let heap = windows_own(&gpu.device, &desc).unwrap();
        // SAFETY: plain creations over a live heap; the mapping is as long as the buffer.
        unsafe {
            let plain = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: 1 << 20,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            };
            let (mut from, mut to): (Option<ID3D12Resource>, Option<ID3D12Resource>) = (None, None);
            gpu.device.CreatePlacedResource(&heap, 0, &plain, D3D12_RESOURCE_STATE_COMMON, None, &mut from).unwrap();
            let back = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
            let into = D3D12_RESOURCE_DESC { Flags: D3D12_RESOURCE_FLAG_NONE, ..plain };
            gpu.device.CreateCommittedResource(&back, D3D12_HEAP_FLAG_NONE, &into, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut to).unwrap();
            let (from, to) = (from.unwrap(), to.unwrap());
            let mapped = |r: &ID3D12Resource| {
                let mut at = std::ptr::null_mut();
                r.Map(0, None, Some(&mut at)).unwrap();
                at.cast::<u32>()
            };
            let at = mapped(&from);
            (0..1 << 18).for_each(|i| at.add(i).write_volatile(i as u32 * 7));
            gpu.run(|list| list.CopyBufferRegion(&to, 0, &from, 0, 1 << 20));
            let at = mapped(&to);
            assert!((0..1 << 18).all(|i| at.add(i).read_volatile() == i as u32 * 7));
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// (Passes by on a card without it.)
    #[test]
    fn the_drivers_heaps_are_written_by_the_processor_and_read_by_the_card() {
        let Some(gpu) = Gpu::get() else { return };
        let all = match seen(&gpu.device) {
            Ok(all) => all,
            Err(why) => return println!("none here: {why}"),
        };
        println!("the driver shows {} MiB", all >> 20);
        let desc = D3D12_HEAP_DESC {
            SizeInBytes: 4 << 20,
            Alignment: D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT.into(),
            Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
            ..Default::default()
        };
        if by_windows(&gpu.device) {
            // (`heap` would go to Windows: the driver's own way is what is tried here.)
            println!("Windows has it too; LARP_PC_RENDER_GPU_UPLOAD=0 tries the driver's");
            return;
        }
        let heap = heap(&gpu.device, &desc).expect("a heap");
        // SAFETY: a plain question.
        assert_eq!(unsafe { heap.GetDesc() }.SizeInBytes, desc.SizeInBytes);
    }
}
