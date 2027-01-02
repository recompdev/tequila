//! Which mapped tables stay on the card when there is not enough for everybody ("When there is not enough" in docs/PC_RENDER.md).
//!
//! Direct3D makes targets, depth textures and whatever shaders write at 0xa0000000 and up, by size, and all that is only read at `NORMAL`
//! (0x78000000). A buffer of `GPU_UPLOAD` it makes one below that (0x77ffffff, as its own calls to the kernel say): it counts for less than any
//! texture of the files, though programs look into the shifts and strides of raw views, and into the places of structures for rays, all through a
//! frame.
//!
//! The rule is EngineHook's for the memory of its descriptors (`descriptor/arena_heap.rs`, `residency.rs`, GPL-3.0-or-later).
use std::sync::OnceLock;

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct3D12::{D3D12_RESIDENCY_PRIORITY_HIGH, ID3D12Device, ID3D12Device1, ID3D12Heap, ID3D12Pageable, ID3D12Resource};
use windows::core::Interface;

/// The least of those tables has so much. What is smaller is mostly pieces of uploads (4 MiB, `transfer.rs`): a copy reads each once, and they are
/// made while the game runs, so they are to go before the textures.
const LEAST: u64 = 8 << 20;

/// A heap, or a buffer with memory of its own, comes beside the engine's buffers ([`super::card::stays`]) if it is one of those tables.
/// `LARP_PC_RESIDENCY_PRIO=0`: as Direct3D made it. (If it fails the memory counts as it did.)
pub(super) fn keep(device: &ID3D12Device, memory: &impl Interface, bytes: u64) {
    static ON: OnceLock<bool> = OnceLock::new();
    if counts(*ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RESIDENCY_PRIO")), bytes) {
        let _ = raise(device, memory);
    }
}

fn counts(on: bool, bytes: u64) -> bool {
    on && bytes >= LEAST
}

/// Only a heap or a resource is given to Direct3D. Other objects are `ID3D12Pageable` too, a queue for one, but with a queue the call does not just
/// fail: the runtime removes the device (`DXGI_ERROR_INVALID_CALL`), and with it all that the process has on the card.
fn raise(device: &ID3D12Device, memory: &impl Interface) -> windows::core::Result<()> {
    if memory.cast::<ID3D12Heap>().is_err() && memory.cast::<ID3D12Resource>().is_err() {
        return Err(E_INVALIDARG.into());
    }
    let (device, memory) = (device.cast::<ID3D12Device1>()?, memory.cast::<ID3D12Pageable>()?);
    // SAFETY: a live object of this device's; both lists live for the call.
    unsafe { device.SetResidencyPriority(1, &Some(memory), &D3D12_RESIDENCY_PRIORITY_HIGH) }?;
    #[cfg(test)]
    tests::RAISED.set(tests::RAISED.get() + 1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};
    use crate::render::views::Mapped;
    use crate::render::{cvv, dlss_inputs};
    use windows::Win32::Graphics::Direct3D12::{D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_NONE};

    thread_local! {
        /// How often this thread has raised something.
        pub(super) static RAISED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn only_tables_count_and_nothing_with_that_off() {
        // The shifts, the strides, the places for rays; a piece of an upload, what stands where nothing is bound.
        let sizes = [8, 8, 32, 4, 1].map(|mib: u64| mib << 20);
        assert_eq!(sizes.map(|bytes| counts(true, bytes)), [true, true, true, false, false]);
        assert_eq!(sizes.map(|bytes| counts(false, bytes)), [false; 5]);
    }

    /// (With `LARP_PC_RESIDENCY_PRIO=0` around the tests none is raised.)
    #[test]
    fn a_mapped_table_is_raised_where_it_is_made() {
        let Some(gpu) = Gpu::get() else { return };
        if !cvv::by_windows(&gpu.device) {
            return;
        }
        let raised = |bytes| {
            let before = RAISED.get();
            let _table = Mapped::new(&gpu.device, bytes).unwrap();
            RAISED.get() - before
        };
        assert_eq!(raised(LEAST), u32::from(dlss_inputs::says("LARP_PC_RESIDENCY_PRIO")));
        assert_eq!(raised(LEAST / 2), 0);
        // What had to go into ordinary memory is not the card's to keep.
        cvv::REFUSE_UPLOAD.set(true);
        assert_eq!(raised(LEAST), 0);
        assert!(!cvv::REFUSE_UPLOAD.get());
    }

    #[test]
    fn mapped_tables_and_buffers_take_the_priority_and_stay_usable() {
        let Some(gpu) = Gpu::get() else { return };
        raise(&gpu.device, &committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 65536, D3D12_RESOURCE_FLAG_NONE)).unwrap();
        let table = Mapped::new(&gpu.device, 65536).unwrap();
        raise(&gpu.device, &table.resource).unwrap();
        table.put(7, 0xabcd_1234);
        assert_eq!(gpu.read_buffer(&table.resource, 28, 4), 0xabcd_1234_u32.to_le_bytes());
    }

    /// (A queue is an `ID3D12Pageable` too. All tests share the device that the call would take away.)
    #[test]
    fn what_is_no_memory_is_refused_without_a_call() {
        let Some(gpu) = Gpu::get() else { return };
        assert!(raise(&gpu.device, &gpu.queue).is_err());
        // SAFETY: a plain query.
        unsafe { gpu.device.GetDeviceRemovedReason() }.expect("the device is there");
    }
}
