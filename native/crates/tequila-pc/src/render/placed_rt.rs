//! Targets in heaps of their own ("Targets in heaps of their own" in docs/PC_RENDER.md). Off unless `LARP_PC_RENDER_PLACED=1`.
//!
//! NVIDIA's driver is said to take three times the memory for a committed target in a format a screen can show: 96 MiB and not 32 at 4K. The same
//! texture placed into a heap of exactly its size takes what Direct3D says it takes. Nothing else about it changes: the resource has the heap as
//! private data, so the two go together, and the heap counts as much as a committed target when memory is short ([`card::stays`]).
//!
//! On an RTX 4080 with driver 621.14 there is nothing to save: committed ones have exactly their size, and a heap beside each makes them slower to
//! create. So it waits until somebody asks for it. `placed_rt_memory_on_this_card` in the tests says what a card and its driver really take.
//!
//! Nothing of ours sets the priority of a single target or takes one from the card. Whoever begins to must name the heap: Direct3D refuses a placed
//! resource there.
//!
//! Adapted from Pint's `placed.rs` (`beerlover/pint`, GPL-3.0-or-later), by way of the drop-in `nv_placed_rt`. Ours calls it where it makes its
//! textures, so nothing of Direct3D's is hooked.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
use windows::core::{GUID, Result};

use super::{card, dlss_inputs, driver_profile::NVIDIA};

/// Under this name a resource keeps its heap.
const HEAP: GUID = GUID::from_u128(0x2f5d_9a61_7c34_4e0b_8a52_d1c6_93be_7f18);

/// How many were placed since the start, their bytes, and how many became committed ones because that failed.
static PLACED: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static FELL_BACK: AtomicU64 = AtomicU64::new(0);

/// `LARP_PC_RENDER_PLACED=1` asks for it. `NV_PLACED_RT=0`, by which the drop-in is turned off, holds here as well.
fn wanted(ours: Option<&str>, drop_in: Option<&str>) -> bool {
    ours.is_some() && dlss_inputs::unless_off(ours) && dlss_inputs::unless_off(drop_in)
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let [ours, drop_in] = ["LARP_PC_RENDER_PLACED", "NV_PLACED_RT"].map(|name| std::env::var(name).ok());
        wanted(ours.as_deref(), drop_in.as_deref())
    })
}

/// The textures it is said of (Pint's rule): plain ones that are drawn to, in a format a screen can show.
fn costs_more(desc: &D3D12_RESOURCE_DESC1) -> bool {
    matches!(
        desc.Format,
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8X8_UNORM
    ) && desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.SampleDesc.Count == 1
        && desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET)
}

/// Who made the card of this device (PCI's number).
fn vendor(device: &ID3D12Device10) -> Option<u32> {
    // SAFETY: plain questions.
    unsafe {
        let id = device.GetAdapterLuid();
        if let Some(card) = card::get()
            && card.device.GetAdapterLuid() == id
        {
            return Some(card.vendor);
        }
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        Some(factory.EnumAdapterByLuid::<IDXGIAdapter1>(id).ok()?.GetDesc1().ok()?.VendorId)
    }
}

/// A texture in the card's memory for nobody but this device: what `CreateCommittedResource3` makes of the same arguments, in a heap of its own if that
/// is asked for and worth it. If it cannot be placed it is a committed one, whose answer is the caller's.
pub(super) fn create(
    device: &ID3D12Device10,
    desc: &D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    clear: Option<&D3D12_CLEAR_VALUE>,
    casts: &[DXGI_FORMAT],
) -> Result<Option<ID3D12Resource>> {
    create_if(on(), device, desc, layout, clear, casts)
}

fn create_if(
    on: bool,
    device: &ID3D12Device10,
    desc: &D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    clear: Option<&D3D12_CLEAR_VALUE>,
    casts: &[DXGI_FORMAT],
) -> Result<Option<ID3D12Resource>> {
    if on && costs_more(desc) && vendor(device) == Some(NVIDIA) {
        match placed(device, desc, layout, clear, casts) {
            Ok((resource, bytes)) => {
                PLACED.fetch_add(1, Relaxed);
                BYTES.fetch_add(bytes, Relaxed);
                return Ok(Some(resource));
            }
            Err(why) => {
                if FELL_BACK.fetch_add(1, Relaxed) == 0 {
                    tracing::warn!("PC renderer: a target could not be placed into a heap of its own ({why}); such ones are committed (said once)");
                }
            }
        }
    }
    committed(device, desc, layout, clear, casts)
}

fn committed(
    device: &ID3D12Device10,
    desc: &D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    clear: Option<&D3D12_CLEAR_VALUE>,
    casts: &[DXGI_FORMAT],
) -> Result<Option<ID3D12Resource>> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let (clear, casts) = (clear.map(std::ptr::from_ref), (!casts.is_empty()).then_some(casts));
    let mut made = None;
    // SAFETY: the description, the clear and the casts live for the call.
    unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, desc, layout, clear, None, casts, &mut made) }?;
    Ok(made)
}

/// The same in a heap of exactly its size, and that size.
fn placed(
    device: &ID3D12Device10,
    desc: &D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    clear: Option<&D3D12_CLEAR_VALUE>,
    casts: &[DXGI_FORMAT],
) -> Result<(ID3D12Resource, u64)> {
    let nothing = windows::core::Error::empty;
    #[cfg(test)]
    if tests::REFUSE.get() {
        return Err(nothing());
    }
    // SAFETY: a plain question; the description lives for the call.
    let size = unsafe { device.GetResourceAllocationInfo2(0, 1, desc, None) };
    if matches!(size.SizeInBytes, 0 | u64::MAX) {
        return Err(nothing());
    }
    // (Windows hands it out empty, as it does a committed resource's memory: `CREATE_NOT_ZEROED` is not among the flags.)
    let of = D3D12_HEAP_DESC {
        SizeInBytes: size.SizeInBytes,
        Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
        Alignment: size.Alignment,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_RT_DS_TEXTURES,
    };
    let (clear, casts) = (clear.map(std::ptr::from_ref), (!casts.is_empty()).then_some(casts));
    let (mut heap, mut made): (Option<ID3D12Heap>, Option<ID3D12Resource>) = (None, None);
    // SAFETY: plain creations; all they are given lives for the call, and the heap as long as what lies in it.
    unsafe {
        device.CreateHeap(&of, &mut heap)?;
        let heap = heap.ok_or_else(nothing)?;
        card::stays(device, &heap, false);
        device.CreatePlacedResource2(&heap, 0, desc, layout, clear, casts, &mut made)?;
        let made = made.ok_or_else(nothing)?;
        made.SetPrivateDataInterface(&HEAP, &heap)?;
        Ok((made, size.SizeInBytes))
    }
}

/// For the line of the textures; nothing unless it is on.
pub(super) fn line() -> Option<String> {
    on().then(|| said([&PLACED, &BYTES, &FELL_BACK].map(|n| n.load(Relaxed))))
}

fn said([placed, bytes, fell_back]: [u64; 3]) -> String {
    format!("; {placed} targets placed in heaps of their own with {} MiB, {fell_back} could not be", bytes >> 20)
}

#[cfg(test)]
#[path = "placed_rt_tests.rs"]
mod tests;
