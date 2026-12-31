//! AMD's compiler of pipelines may read next to nothing and fall, and the game with it. That one fault of its is caught: the pipeline is not there,
//! what it draws is missing, and the game goes on.
//!
//! On an AMD card under Windows; `LARP_COMPILER_GUARD=0` leaves the fault to Windows. From Tequila's `crates/larp-gpu/src/pipeline/compiler_guard.rs`
//! (after iceboerg00/larp-amd fdfe2bd via VGLALALA/vodka-rdna bbd26617, GPL-3.0).
//!
//! And one program is not given to it at all: the one that draws the depth of panes of glass that can break, with which it stands still or falls on RDNA 2
//! and 4. It runs on the cards of RDNA 3 alone; `LARP_AMD_GLASS_PREPASS=1`: on all, `0`: on none. From Tequila's `pipeline/make.rs` (after VGLALALA #1161
//! and vodka-rdna #27, #41 and #47, GPL-3.0).
use std::ffi::c_void;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{D3D12_PIPELINE_STATE_STREAM_DESC, ID3D12Device2, ID3D12PipelineState};
use windows::core::{GUID, HRESULT, HSTRING, Interface, Result, Type};

const AMD: u32 = 0x1002;

#[repr(C)]
#[derive(Default)]
struct Fault {
    instruction: usize,
    module: usize,
    read: usize,
}

unsafe extern "C" {
    fn tequila_guarded_pipeline(device: *mut c_void, desc: *const D3D12_PIPELINE_STATE_STREAM_DESC, iid: *const GUID, out: *mut *mut c_void, fault: *mut Fault) -> HRESULT;
}

static ON: AtomicBool = AtomicBool::new(false);

fn wanted(vendor: u32, wine: bool, asked: Option<&str>) -> bool {
    vendor == AMD && !wine && !asked.is_some_and(|v| ["0", "off", "false"].iter().any(|o| v.trim().eq_ignore_ascii_case(o)))
}

const GLASS: u64 = 0xcad3_ecfd_cdcf_2a7d;
/// Breaking-glass pass. On NVIDIA RTX 50 cards it hangs the device (`0x887A0006`) when a car crashes or a window shatters
/// (ka1qux, clancy-larp commit 905af51, GPL-3.0-or-later).
const BROKEN_GLASS: u64 = 0xaad4_4729_dfb5_ab59;
/// AMD's card (PCI's number of it; 0: another's).
static CARD: AtomicU32 = AtomicU32::new(0);

/// (Each by itself: the RX 7600M XT has a number among those of older cards.)
fn has_rdna3(card: u32) -> bool {
    matches!(card, 0x744C | 0x747E | 0x73F0 | 0x7480 | 0x7483 | 0x7499 | 0x749F)
}

fn left_out(card: u32, asked: Option<&str>) -> bool {
    card != 0
        && match asked.map(str::trim) {
            Some("1") => false,
            Some("0") => true,
            _ => !has_rdna3(card),
        }
}

/// What `LARP_BROKEN_GLASS` asks for: `0` leaves [`BROKEN_GLASS`] out on any card, `1` draws it on all; otherwise RTX 50 cards skip it.
fn glass_whole(asked: Option<&str>, blackwell: bool) -> bool {
    match asked.map(str::trim) {
        Some("0") => true,
        Some("1") => false,
        _ => blackwell,
    }
}

/// Whether [`BROKEN_GLASS`] is left out on this card (`LARP_BROKEN_GLASS`).
pub(super) fn glass_stays_whole() -> bool {
    static OUT: OnceLock<bool> = OnceLock::new();
    *OUT.get_or_init(|| glass_whole(std::env::var("LARP_BROKEN_GLASS").ok().as_deref(), super::card::is_blackwell()))
}

/// Why a pipeline of these programs is not made on this card.
pub(super) fn leaves_out(programs: impl Iterator<Item = u64>) -> Option<&'static str> {
    static OUT: OnceLock<bool> = OnceLock::new();
    let card = CARD.load(Relaxed);
    let (mut has_glass, mut has_broken_glass) = (false, false);
    for hash in programs {
        has_glass |= hash == GLASS;
        has_broken_glass |= hash == BROKEN_GLASS;
    }
    if has_broken_glass && glass_stays_whole() {
        return Some("RTX 50 cards hang in the breaking-glass pass (LARP_BROKEN_GLASS=1 draws it anyway)");
    }
    if card == 0 || !has_glass {
        return None;
    }
    let out = *OUT.get_or_init(|| {
        let out = left_out(card, std::env::var("LARP_AMD_GLASS_PREPASS").ok().as_deref());
        tracing::info!("PC renderer: the depth of panes of glass is {} on this card of AMD's ({card:#06x}; LARP_AMD_GLASS_PREPASS)", if out { "left out" } else { "drawn" });
        out
    });
    out.then_some("AMD's compiler stands still or falls over the depth of panes of glass on this card (LARP_AMD_GLASS_PREPASS=1 makes it all the same)")
}

/// Pipelines are made on a card of `vendor` from now on, its `card`.
pub(super) fn for_card(vendor: u32, card: u32) {
    CARD.store(if vendor == AMD { card } else { 0 }, Relaxed);
    let on = wanted(vendor, crate::panels::f1::base::rig::on_wine(), std::env::var("LARP_COMPILER_GUARD").ok().as_deref());
    ON.store(on, Relaxed);
}

/// The pipeline of a description. `of`: what it is made of, for the log.
///
/// # Safety
/// The description and all it points at are whole while this runs.
pub(super) unsafe fn pipeline(device: &ID3D12Device2, desc: &D3D12_PIPELINE_STATE_STREAM_DESC, of: &dyn Display) -> Result<ID3D12PipelineState> {
    // SAFETY: the caller's.
    let made = unsafe { if ON.load(Relaxed) { guarded(device, desc, of) } else { device.CreatePipelineState(desc) } };
    if let Ok(made) = &made
        && named()
    {
        // SAFETY: a pipeline of ours.
        _ = unsafe { made.SetName(&HSTRING::from(of.to_string())) };
    }
    made
}

/// `LARP_PC_RENDER_NAMES=1`, a tool: pipelines carry the names of their programs, for a profiler of the card's maker.
fn named() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_RENDER_NAMES").is_ok_and(|v| v.trim() == "1"))
}

unsafe fn guarded(device: &ID3D12Device2, desc: &D3D12_PIPELINE_STATE_STREAM_DESC, of: &dyn Display) -> Result<ID3D12PipelineState> {
    let (mut fault, mut out) = (Fault::default(), std::ptr::null_mut());
    // SAFETY: the caller's description, and an interface that is asked for by its own number.
    let said = unsafe { tequila_guarded_pipeline(device.as_raw(), desc, &ID3D12PipelineState::IID, &mut out, &mut fault) };
    if fault.module != 0 {
        tracing::error!(
            "PC renderer: AMD's compiler fell over {of} (amdxc64.dll+{:#x} reads {:#x}); caught (LARP_COMPILER_GUARD), what this draws is missing",
            fault.instruction - fault.module,
            fault.read
        );
    }
    said.ok()?;
    // SAFETY: a call that went well has given what was asked for.
    unsafe { ID3D12PipelineState::from_abi(out) }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, HMODULE};
    use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_RECORD;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

    use super::*;

    #[test]
    fn rtx_50_cards_skip_broken_glass_unless_overridden() {
        assert_eq!(
            [None, Some("0"), Some("1 "), Some("x")].map(|asked| [glass_whole(asked, true), glass_whole(asked, false)]),
            [[true, false], [true; 2], [false; 2], [true, false]]
        );
    }

    #[test]
    fn panes_of_glass_are_left_out_where_the_compiler_falls_over_them() {
        let (rx_7900, rx_6800, rx_9070) = (0x744C, 0x73BF, 0x7550);
        assert_eq!([0, rx_7900, 0x73F0, rx_6800, rx_9070].map(|card| left_out(card, None)), [false, false, false, true, true]);
        assert_eq!([0, rx_7900, rx_6800].map(|card| left_out(card, Some("0"))), [false, true, true]);
        assert_eq!([0, rx_7900, rx_6800].map(|card| left_out(card, Some("1"))), [false; 3]);
        assert!(leaves_out([1, 2].into_iter()).is_none());
    }

    #[test]
    fn it_is_for_amd_under_windows() {
        assert!([None, Some("1"), Some("x")].iter().all(|a| wanted(AMD, false, *a) && !wanted(0x10de, false, *a) && !wanted(AMD, true, *a)));
        assert!([Some("0"), Some(" Off ")].iter().all(|a| !wanted(AMD, false, *a)));
    }

    #[test]
    fn only_a_read_next_to_nothing_in_the_compiler_is_caught() {
        unsafe extern "C" {
            fn tequila_compiler_filter(record: *const EXCEPTION_RECORD, compiler: HMODULE, fault: *mut Fault) -> i32;
        }
        // (The test's own program stands for the compiler.)
        // SAFETY: plain questions.
        let (image, other) = unsafe { (GetModuleHandleW(std::ptr::null()), GetModuleHandleW(windows_sys::w!("ntdll.dll"))) };
        let caught = |r: &EXCEPTION_RECORD, module| {
            let mut fault = Fault::default();
            // SAFETY: it only looks at the record.
            let caught = unsafe { tequila_compiler_filter(r, module, &mut fault) } == 1;
            assert_eq!(caught, fault.module != 0);
            caught
        };
        let good = EXCEPTION_RECORD {
            ExceptionCode: EXCEPTION_ACCESS_VIOLATION,
            ExceptionAddress: image.cast(),
            NumberParameters: 2,
            ExceptionInformation: std::array::from_fn(|i| if i == 1 { 8 } else { 0 }),
            ..Default::default()
        };
        assert!(caught(&good, image) && !caught(&good, other) && !caught(&good, std::ptr::null_mut()));
        let mut spoilt = [good; 5];
        spoilt[0].ExceptionInformation[0] = 1;
        spoilt[1].ExceptionInformation[1] = 0x1_0000;
        spoilt[2].ExceptionFlags = 1;
        spoilt[3].NumberParameters = 1;
        spoilt[4].ExceptionCode = 0xe06d_7363u32 as i32;
        assert!(spoilt.iter().all(|r| !caught(r, image)));
    }

    /// The way through C makes the same pipelines, and says the same of those there cannot be.
    #[test]
    fn guarded_pipelines_are_pipelines() {
        let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
        let device: ID3D12Device2 = gpu.device.cast().unwrap();
        let nothing = D3D12_PIPELINE_STATE_STREAM_DESC::default();
        // SAFETY: a description of nothing.
        let [with, without] = unsafe { [guarded(&device, &nothing, &"nothing"), device.CreatePipelineState(&nothing)] }.map(|r| r.map(drop).unwrap_err().code());
        assert_eq!(with, without);
    }
}
