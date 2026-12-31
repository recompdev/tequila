//! Limits the extra scene-selection range while aiming and during the return from any weapon zoom
//! to eliminate repeated ADS / scoped-zoom frame-time spikes without changing camera FOV or input.
//!
//! Adapted from Rum (`37a5c331a0`), originally PengVIn (`d6752affce`, GPL-3.0-or-later).
//! Byte-verified before patching; if the title build differs it logs a warning and stays off.
//! Active by default; set `LARP_AIM_SELECTION=0` before launch to keep stock behavior.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, Ordering::Relaxed};
use std::time::Instant;

const SWITCH: &str = "LARP_AIM_SELECTION";

const IDLE: u64 = 0;
const AIMING: u64 = u64::MAX;
const MAX_RETURN_US: u64 = 400_000;

const MARGIN_STORE_RVA: usize = 0x3E5_7433;
const MARGIN_STORE_BYTES: [u8; 8] = [0xC5, 0xFA, 0x11, 0x05, 0xCD, 0x23, 0xE1, 0x02];
const SCALE_CALL_RVA: usize = 0x3E5_7405;
const SCALE_CALL_BYTES: [u8; 5] = [0xE8, 0x56, 0x0F, 0x44, 0xFF];
const SCALE_ORIG_RVA: usize = 0x329_8360;
const AIM_BYTE_RVA: usize = 0x98D_7819;

#[derive(Default)]
struct Selection(AtomicU64);

impl Selection {
    fn sample(&self, aim: u8, fov: f32, native: f32, now_us: u64) -> f32 {
        let mut old = self.0.load(Relaxed);
        loop {
            let next = if aim == 1 {
                AIMING
            } else if aim != 0 || !fov.is_finite() || !native.is_finite() || native <= 1.0 {
                IDLE
            } else if old == AIMING {
                // Only a 1 -> 0 transition starts the hold window so scoped and standard sights share it.
                now_us + MAX_RETURN_US
            } else if now_us < old {
                old
            } else {
                IDLE
            };
            if old != next {
                if let Err(actual) = self.0.compare_exchange_weak(old, next, Relaxed, Relaxed) {
                    old = actual;
                    continue;
                }
            }
            return if next != IDLE && native > 1.0 { 1.0 } else { native };
        }
    }
}

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

fn scale(aim: u8, fov: f32, native: f32) -> f32 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    static CAMERA: Selection = Selection(AtomicU64::new(IDLE));
    CAMERA.sample(aim, fov, native, START.elapsed().as_micros() as u64)
}

extern "win64" fn scene_fov_scale(fov: f32) -> f32 {
    let base = IMAGE_BASE.load(Ordering::Acquire);
    // SAFETY: installed only after exact byte verification on `base` before the title runs.
    let (native, aim) = unsafe {
        let original: extern "win64" fn(f32) -> f32 = std::mem::transmute(base + SCALE_ORIG_RVA);
        let native = original(fov);
        (native, ((base + AIM_BYTE_RVA) as *const u8).read_volatile())
    };
    scale(aim, fov, native)
}

/// Installs the byte-verified aim-selection cap unless opted out via `LARP_AIM_SELECTION=0`.
///
/// # Safety
/// The title image of size `image_size` is mapped at `base` and has not started yet.
pub(super) unsafe fn install(base: usize, image_size: usize) {
    if !super::enabled(SWITCH) {
        tracing::info!("aim_selection: off ({SWITCH}=0)");
        return;
    }
    if base == 0
        || MARGIN_STORE_RVA + MARGIN_STORE_BYTES.len() > image_size
        || SCALE_CALL_RVA + SCALE_CALL_BYTES.len() > image_size
        || AIM_BYTE_RVA >= image_size
    {
        return;
    }
    // SAFETY: verified bounds; `larp_loader::patch` checks original bytes before writing.
    if let Err(why) = unsafe { larp_loader::patch(base + MARGIN_STORE_RVA, &MARGIN_STORE_BYTES, &[0x90; 8]) } {
        tracing::warn!("aim_selection: margin site mismatch (left intact): {why}");
        return;
    }
    IMAGE_BASE.store(base, Ordering::Release);
    // SAFETY: verified bounds; `larp_loader::call_site` checks original call bytes before redirecting.
    if let Err(why) = unsafe { larp_loader::call_site(base + SCALE_CALL_RVA, &SCALE_CALL_BYTES, scene_fov_scale as *const () as usize) } {
        let _ = unsafe { larp_loader::patch(base + MARGIN_STORE_RVA, &[0x90; 8], &MARGIN_STORE_BYTES) };
        tracing::warn!("aim_selection: scale call mismatch (rolled back): {why}");
        return;
    }
    tracing::info!("aim_selection: active (ADS/zoom range capped to 1.0, 400 ms release hold; {SWITCH}=0 disables)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aim_cap_holds_through_release_and_resets_on_reaim_or_invalid() {
        let s = Selection::default();
        assert_eq!(s.sample(0, 35.0, 1.31, 0), 1.31);
        assert_eq!(s.sample(1, 35.0, 1.31, 1), 1.0);
        assert_eq!(s.sample(0, 18.2, 2.59, 10_000), 1.0);
        assert_eq!(s.sample(1, 38.0, 1.20, 210_000), 1.0);
        assert_eq!(s.sample(0, 35.0, 1.31, 310_000), 1.0);
        assert_eq!(s.sample(0, 35.0, 1.31, 709_999), 1.0);
        assert_eq!(s.sample(0, 35.0, 1.31, 710_000), 1.31);
        // Invalid values clear hold immediately.
        assert_eq!(s.sample(1, 18.0, 2.59, 800_000), 1.0);
        assert_eq!(s.sample(2, 20.0, 1.31, 800_001), 1.31);
    }

    #[test]
    fn scale_call_targets_original_function() {
        assert_eq!(SCALE_CALL_BYTES[0], 0xE8);
        let disp = i32::from_le_bytes(SCALE_CALL_BYTES[1..].try_into().unwrap());
        assert_eq!((SCALE_CALL_RVA + 5).wrapping_add_signed(disp as isize), SCALE_ORIG_RVA);
    }
}
