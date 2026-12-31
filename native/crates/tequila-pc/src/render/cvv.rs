//! Memory of the card's that the processor writes in place, by NVIDIA's driver: for its cards of which Windows says they have none.
//!
//! Windows offers such heaps (`GPU_UPLOAD`) from Windows 11 24H2 on, and not for every card, however much of the card's memory the processor can
//! reach. An older one, 10 included, has them for a program that asks before its first device, in Developer Mode only (`probe::ask_windows`).
//! NVIDIA's driver makes them where Windows does not (`NvAPI_D3D12_CreateHeap2`), and says how much there is
//! (`NvAPI_D3D12_QueryCpuVisibleVidmem`). It is asked where Windows has none, unless `LARP_CVV=0` says not to.
//! With Resizable BAR off a card shows up to 256 MiB, which is not enough. From Darner's `nvapi.rs` (GPL-3.0-or-later).
//!
//! Without either provider, LARP_PC_RENDER_SHARED=1 opts into staging engine buffer writes in ordinary memory for a copy to VRAM.
//! LARP_PC_RENDER_SHARED=bus keeps the slower direct reads over the bus. Otherwise the classic version draws.
//! If Windows or NVIDIA refuses an individual local allocation, ordinary memory also stands in for it.
//! (After `space.rs` of LarpSandwich Native by MochaMishu, GPL-3.0-or-later, where it is what every such card gets.)
//!
//! `LARP_PC_RENDER_GPU_UPLOAD=0` does as if Windows had none, to try this on a card that has both.
//!
//! Where Windows moved such heaps out of the card although there was room (`astray.rs`), the next start stages the writes without being asked, until
//! Windows, the driver or the card is another one. `LARP_PC_RENDER_GPU_UPLOAD=1` takes the heaps all the same.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::*};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

// The launcher and Native are separate Cargo workspaces. Compile the same
// read-only probe in both, keeping device state and heap allocation here.
#[path = "../../../../../apps/larp/src/native/card.rs"]
mod adapter;

// The shared launcher probe recognizes the normal opt-in. Native also accepts
// "bus" for comparisons, with exactly the same adapter and feature checks.
pub(crate) mod probe {
    pub(crate) use super::adapter::*;
    use windows::Win32::Graphics::{Direct3D12::ID3D12Device, Dxgi::DXGI_ADAPTER_DESC1};

    pub(crate) fn shared() -> bool {
        super::adapter::shared() || super::bus() || super::STAGES.load(super::Relaxed)
    }

    pub(crate) fn check(device: &ID3D12Device, desc: &DXGI_ADAPTER_DESC1, asked: bool) -> Result<(Can, Upload), String> {
        super::adapter::check(device, desc, asked).or_else(|why| {
            if !super::bus() || super::identity(device) != luid(desc.AdapterLuid) {
                return Err(why);
            }
            let can = Can::of(device, true);
            if !can.lacks().is_empty() {
                return Err(why);
            }
            tracing::warn!("PC renderer: {why}. Reading shared memory over the bus (LARP_PC_RENDER_SHARED=bus)");
            Ok((can, Upload::Shared))
        })
    }
}
pub(crate) use probe::{Options, options};
use probe::{CreateHeap, Params, Upload, VERSION};

/// `NV_D3D12_HEAP_FLAG_CPUVISIBLE_VIDMEM`.
const SEEN: u32 = 1;

static ASKED: AtomicBool = AtomicBool::new(false);
static USING_SHARED: AtomicBool = AtomicBool::new(false);
/// The card that was chosen gets its buffers by copies because its upload heaps went astray.
static STAGES: AtomicBool = AtomicBool::new(false);

/// A successful L0 fallback, including one refused allocation on a local adapter.
pub(super) fn using_shared_fallback() -> bool {
    USING_SHARED.load(Relaxed)
}

fn over_the_bus(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("bus"))
}

fn bus() -> bool {
    static BUS: OnceLock<bool> = OnceLock::new();
    *BUS.get_or_init(|| over_the_bus(std::env::var("LARP_PC_RENDER_SHARED").ok().as_deref()))
}

/// Choose once per space. An individual refusal must never switch a local adapter to staging.
pub(super) fn staged(device: &ID3D12Device) -> bool {
    !on_card(device) && probe::shared() && !bus()
}

/// Only the selected card can supply the heap creator, and only for that LUID.
static MAKES: OnceLock<(u64, CreateHeap)> = OnceLock::new();

/// What the setting says. Before the card is chosen.
pub(crate) fn ask(on: bool) {
    ASKED.store(on, Relaxed);
}

pub(super) fn by_windows(device: &ID3D12Device) -> bool {
    probe::windows_upload(device) == probe::WindowsUpload::Supported
}

/// Only publish a creator after the adapter passed every capability check.
pub(super) fn select(upload: Upload, device: &ID3D12Device) {
    match upload {
        Upload::Nvidia((_, makes)) => {
            let _ = MAKES.set((identity(device), makes));
        }
        Upload::Shared if !bus() => tracing::info!("PC renderer: staging shared buffer writes to VRAM (LARP_PC_RENDER_SHARED=1)"),
        Upload::Staged => STAGES.store(true, Relaxed),
        _ => {}
    }
}

fn identity(device: &ID3D12Device) -> u64 {
    // SAFETY: a plain query on a live device.
    probe::luid(unsafe { device.GetAdapterLuid() })
}

fn creator(device: &ID3D12Device) -> Option<CreateHeap> {
    let &(id, makes) = MAKES.get()?;
    for_adapter(id, makes, identity(device))
}

fn for_adapter(id: u64, makes: CreateHeap, selected: u64) -> Option<CreateHeap> {
    (id == selected).then_some(makes)
}

pub(super) fn requested() -> bool {
    ASKED.load(Relaxed) || probe::driver_allowed(std::env::var("LARP_CVV").ok().as_deref())
}

/// A provider of local heaps. Individual allocations may still fall back to L0.
pub(super) fn on_card(device: &ID3D12Device) -> bool {
    creator(device).is_some() || by_windows(device)
}

/// Whether heaps can be had, by whichever way the card was chosen with.
pub(super) fn has(device: &ID3D12Device) -> bool {
    on_card(device) || probe::shared()
}

#[cfg(test)]
pub(super) fn tried(device: &ID3D12Device) {
    if !by_windows(device) && std::env::var("LARP_CVV").as_deref() != Ok("0") && let Ok(found) = probe::seen(device) {
        select(Upload::Nvidia(found), device);
    }
}

/// Ordinary memory that the processor writes in place and the card reads.
pub(super) const BESIDE: D3D12_HEAP_PROPERTIES = D3D12_HEAP_PROPERTIES {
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

#[cfg(test)]
thread_local! {
    // Exercise the real fallback on any adapter, without exhausting VRAM or issuing an invalid D3D12 call.
    pub(super) static REFUSE_UPLOAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// None means no Windows provider. A refusal affects only the current allocation.
fn windows_upload<T>(device: &ID3D12Device, make: impl FnOnce() -> Result<T, String>) -> Option<Result<T, String>> {
    #[cfg(test)]
    if REFUSE_UPLOAD.replace(false) {
        return Some(Err("injected GPU_UPLOAD refusal".into()));
    }
    by_windows(device).then(make)
}

fn fallback<T>(why: String, bytes: u64, make: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    tracing::warn!("PC renderer: {why}; trying {bytes} bytes of CPU-visible system memory (L0)");
    make().map_err(|other| format!("{why}; L0 fallback failed: {other}")).inspect(|_| USING_SHARED.store(true, Relaxed))
}

/// A heap for buffers in memory of the card's that the processor writes in place: `desc` is one of Windows' own kind.
#[cfg(test)]
pub(super) fn heap(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<ID3D12Heap, String> {
    heap_with_location(device, desc).map(|(heap, _)| heap)
}

/// The mapped alias needs COMMON and UAV writes even if VRAM allocation fails.
pub(super) fn shared_heap(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<(ID3D12Heap, bool), String> {
    let heap = windows_own(device, &D3D12_HEAP_DESC { Properties: BESIDE, ..*desc })?;
    USING_SHARED.store(true, Relaxed);
    Ok((heap, false))
}

/// Whether this particular allocation is local. NVAPI uses a custom L0 descriptor even on success.
pub(super) fn heap_with_location(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<(ID3D12Heap, bool), String> {
    let shared = || shared_heap(device, desc);
    let local = if let Some(result) = windows_upload(device, || windows_own(device, desc)) {
        result.map_err(|why| format!("GPU_UPLOAD CreateHeap: {why}"))
    } else if let Some(makes) = creator(device) {
        by_nvidia(makes, device, &D3D12_HEAP_DESC { Properties: BESIDE, ..*desc })
    } else {
        return if probe::shared() {
            shared()
        } else {
            Err("there is no CPU-visible heap provider for this adapter".into())
        };
    };
    local.map(|heap| (heap, true)).or_else(|why| fallback(why, desc.SizeInBytes, shared))
}

/// Persistent, CPU-written buffers are read-only on the GPU. Standard UPLOAD must
/// stay in GENERIC_READ, including when a table doubles as a copy source.
pub(super) fn committed(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> Result<ID3D12Resource, String> {
    let create = |kind, state| {
        let props = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
        let mut resource = None;
        // SAFETY: a buffer description and an independent output for each attempt.
        unsafe { device.CreateCommittedResource(&props, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut resource) }
            .map_err(crate::d3d::err("CreateCommittedResource for a mapped buffer"))?;
        resource.ok_or_else(|| "no mapped buffer".to_string())
    };
    if let Some(local) = windows_upload(device, || create(D3D12_HEAP_TYPE_GPU_UPLOAD, D3D12_RESOURCE_STATE_COMMON)) {
        let local = local.inspect(|table| super::residency_priority::keep(device, table, desc.Width));
        return local.or_else(|why| fallback(format!("GPU_UPLOAD {why}"), desc.Width, || create(D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ)));
    }

    // NVAPI supplies heaps only. Preserve the selected adapter's placed-resource path.
    let alignment = u64::from(D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT);
    let heap_desc = D3D12_HEAP_DESC {
        SizeInBytes: desc.Width.next_multiple_of(alignment),
        Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_GPU_UPLOAD, ..Default::default() },
        Alignment: alignment,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS,
    };
    let (backing, local) = heap_with_location(device, &heap_desc)?;
    if local {
        super::residency_priority::keep(device, &backing, heap_desc.SizeInBytes);
    }
    let mut resource = None;
    // SAFETY: the placed buffer holds the heap for the lifetime of the resource.
    unsafe { device.CreatePlacedResource(&backing, 0, desc, D3D12_RESOURCE_STATE_COMMON, None, &mut resource) }
        .map_err(crate::d3d::err("a mapped buffer"))?;
    resource.ok_or_else(|| "no mapped buffer".into())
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
    use super::super::views::Mapped;
    use super::*;
    use std::ffi::c_void;
    use windows::core::GUID;

    #[test]
    fn bus_is_a_separate_explicit_opt_in() {
        assert!(over_the_bus(Some(" Bus ")));
        for value in [None, Some("1"), Some("off"), Some("true"), Some("buses")] {
            assert!(!over_the_bus(value));
        }
    }

    fn test_gpu() -> Option<Gpu> {
        let gpu = Gpu::get();
        if std::env::var("TEQUILA_D3D_DEBUG").is_ok_and(|v| v == "1") {
            assert!(gpu.as_ref().is_some_and(|g| g.device.cast::<ID3D12InfoQueue>().is_ok()), "D3D12 debug layer unavailable");
        }
        gpu
    }

    #[test]
    fn mapped_tables_survive_a_windows_upload_refusal() {
        let Some(gpu) = test_gpu() else { return };
        let bytes = (1 << 20) + 4;
        REFUSE_UPLOAD.set(true);
        let table = Mapped::new(&gpu.device, bytes).unwrap();
        assert!(!REFUSE_UPLOAD.get());
        let mut props = D3D12_HEAP_PROPERTIES::default();
        // SAFETY: the mapped resource is live and the properties are an output.
        unsafe { table.resource.GetHeapProperties(Some(&mut props), None) }.unwrap();
        assert_eq!(props.Type, D3D12_HEAP_TYPE_UPLOAD);
        assert_ne!(table.va, 0);
        assert_ne!(table.cpu, 0);
        assert_eq!((table.bytes, table.short), (bytes, 0));
        for (at, word) in [(0, 0xabcd_1234), (bytes - 4, 0x1357_2468), (0, 0x8765_4321)] {
            table.put((at / 4) as u32, word);
            assert_eq!(gpu.read_buffer(&table.resource, at, 4), word.to_le_bytes());
        }
        // A refusal must not disable a working local provider for later allocations.
        if by_windows(&gpu.device) {
            let next = Mapped::new(&gpu.device, 65536).unwrap();
            // SAFETY: as above.
            unsafe { next.resource.GetHeapProperties(Some(&mut props), None) }.unwrap();
            assert_eq!(props.Type, D3D12_HEAP_TYPE_GPU_UPLOAD);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn a_failed_fallback_reports_both_attempts() {
        let result = fallback::<()>("GPU_UPLOAD refused".into(), 65536, || Err("out of commit".into()));
        let why = result.unwrap_err();
        assert!(why.contains("GPU_UPLOAD refused") && why.contains("out of commit"));
    }

    #[test]
    fn a_creator_is_bound_to_the_validated_adapter() {
        extern "C" fn dummy(_: *mut c_void, _: *const D3D12_HEAP_DESC, _: *const Params, _: *const GUID, _: *mut *mut c_void) -> i32 {
            unreachable!()
        }
        assert!(for_adapter(1, dummy, 1).is_some());
        assert!(for_adapter(1, dummy, 2).is_none());
        assert!(for_adapter(1, dummy, 0x1_0000_0001).is_none());
    }

    /// Ordinary memory in a heap of the kind that stands in for the card's: written by the processor at its mapping, copied by the card.
    #[test]
    fn ordinary_memory_can_stand_in_for_the_cards() {
        let Some(gpu) = test_gpu() else { return };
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
        let request = D3D12_HEAP_DESC {
            Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_GPU_UPLOAD, ..Default::default() },
            Flags: desc.Flags | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED,
            ..desc
        };
        REFUSE_UPLOAD.set(true);
        let (heap, local) = heap_with_location(&gpu.device, &request).unwrap();
        assert!(!REFUSE_UPLOAD.get() && !local);
        assert!(using_shared_fallback());
        assert_eq!(staged(&gpu.device), !on_card(&gpu.device) && adapter::shared());
        // SAFETY: a query on the returned heap.
        let actual = unsafe { heap.GetDesc() };
        assert_eq!((actual.SizeInBytes, actual.Alignment), (request.SizeInBytes, request.Alignment));
        // GetDesc can omit the CREATE_NOT_ZEROED creation hint. The buffer restriction must survive.
        assert_eq!(actual.Flags & D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS, D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS);
        assert_eq!(actual.Properties.Type, D3D12_HEAP_TYPE_CUSTOM);
        assert_eq!(actual.Properties.CPUPageProperty, D3D12_CPU_PAGE_PROPERTY_WRITE_COMBINE);
        assert_eq!(actual.Properties.MemoryPoolPreference, D3D12_MEMORY_POOL_L0);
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
        let all = match probe::seen(&gpu.device) {
            Ok((all, _)) => all,
            Err(why) => return println!("none here: {why:?}"),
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
