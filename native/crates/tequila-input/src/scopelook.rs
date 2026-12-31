//! Through a scope the mouse turns the view as much slower as the scope magnifies, for build 1.0.2.1 (RVAs from the preferred base
//! `0x140000000`).
//!
//! The mouse's counts are scaled by the camera's own zoom scales (`LookInputBlock + 0x30`, `+ 0x34`: [`crate::mouselook`]). Those were read
//! as 1.0 with a scope of 8.6 degrees up, so the same movement crossed about six times as much of the picture as without it.
//!
//! What the camera shows is known where the title makes the main viewport: the one call of `0x140874e80` (`rcx` the viewport, `rdx` the camera's
//! frame) reads the vertical field of view in degrees at `+0x50` of the frame, near and far behind it. That call is redirected to read the
//! number on its way. Nothing of the title's is written.
//!
//! The place, the views of scopes and other sights, and the scale by the tangent of half the view are from PsyX84's pull request 3932 for LarpCity
//! (`crates/larp-hle/src/fov.rs`, `modules/gameinput/mouse.rs`), GPL-3.0-or-later.
//!
//! `LARP_SCOPE_LOOK=0` leaves scopes to the title's scales alone; a number from 0.1 to 4 makes the mouse that much faster or slower through one.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use larp_loader::callhook::{self, Regs};

/// `call 0x140874e80`: the viewport made from the camera's frame.
const VIEWPORT_CALL: usize = 0x04a2_4896;
const VIEWPORT_FROM_FRAME: usize = 0x0087_4e80;
/// Where that reads the view (degrees), near and far: `vmovss xmm1, [rdi + 0x50]; vmovss xmm3, [rdi + 0x54]`.
const READS_AT: usize = 0x0087_5378;
const READS: [u8; 10] = [0xc5, 0xfa, 0x10, 0x4f, 0x50, 0xc5, 0xfa, 0x10, 0x5f, 0x54];
const FRAME_VIEW: u64 = 0x50;

/// Below this many degrees the player looks through something that magnifies: scopes begin at about 18, other sights stay at about 21 or above.
const SCOPE_VIEW: f32 = 20.0;
/// The title's ordinary view on foot, which the sensitivity is for.
const ORDINARY_VIEW: f32 = 50.0;
/// No scope is slower than this.
const SLOWEST: f32 = 0.05;

/// The view of the last frame in degrees, `f32` bits (0: none yet).
static VIEW: AtomicU32 = AtomicU32::new(0);

/// `LARP_SCOPE_LOOK`: `None` for off, else the factor (1 unless a usable number is given).
fn factor_of(given: Option<&str>) -> Option<f32> {
    let Some(text) = given.map(str::trim).filter(|t| !t.is_empty()) else { return Some(1.0) };
    if matches!(text.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no") {
        return None;
    }
    Some(text.parse::<f32>().ok().filter(|f| (0.1..=4.0).contains(f)).unwrap_or(1.0))
}

fn factor() -> Option<f32> {
    static FACTOR: OnceLock<Option<f32>> = OnceLock::new();
    *FACTOR.get_or_init(|| factor_of(std::env::var("LARP_SCOPE_LOOK").ok().as_deref()))
}

/// How much slower a view of so many degrees turns than the ordinary one, for the picture to move as far with the same movement of the mouse.
fn magnified(view: f32) -> f32 {
    let half = |v: f32| (v.to_radians() / 2.0).tan();
    (half(view) / half(ORDINARY_VIEW)).clamp(SLOWEST, 1.0)
}

/// The title's zoom scale, and through a scope no more than its magnification asks for, times the player's `factor`.
fn scaled(title: f32, view: f32, factor: Option<f32>) -> f32 {
    match factor {
        Some(factor) if (1.0..SCOPE_VIEW).contains(&view) => title.min(magnified(view)) * factor,
        _ => title,
    }
}

/// [`scaled`] for what the camera shows now.
pub(crate) fn scale(title: f32) -> f32 {
    scaled(title, f32::from_bits(VIEW.load(Ordering::Relaxed)), factor())
}

/// Before the viewport is made.
unsafe extern "C" fn viewport_made(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers.
    let frame = unsafe { (*regs).rdx };
    if frame < 0x1_0000 {
        return;
    }
    // SAFETY: the call's second argument, whose field the function reads itself right after this.
    let view = unsafe { ((frame + FRAME_VIEW) as *const f32).read_unaligned() };
    VIEW.store(view.to_bits(), Ordering::Relaxed);
}

/// Redirects the call when it and the code that reads the view are build 1.0.2.1's.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(crate) unsafe fn install(base: usize, image_size: usize) {
    if factor().is_none() {
        tracing::info!("mouse aiming: scopes keep the title's own scale (LARP_SCOPE_LOOK=0)");
        return;
    }
    let ends = (VIEWPORT_CALL + 5).max(READS_AT + READS.len());
    // SAFETY: inside the mapped image, whose headers gave its size.
    if ends > image_size || unsafe { std::slice::from_raw_parts((base + READS_AT) as *const u8, READS.len()) } != READS {
        tracing::warn!("mouse aiming: the title's viewport code differs (another build?): scopes keep its own scale");
        return;
    }
    // SAFETY: the caller's promise; `redirect_call` checks the 5 bytes are that call.
    match unsafe { callhook::redirect_call(base + VIEWPORT_CALL, base + VIEWPORT_FROM_FRAME, viewport_made) } {
        Ok(()) => tracing::info!("mouse aiming: through a scope as slow as it magnifies (LARP_SCOPE_LOOK=0 turns this off)"),
        Err(e) => tracing::warn!("mouse aiming: scopes keep the title's own scale: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_moves_the_picture_as_far_as_the_ordinary_view() {
        // How much of the picture's height a small turn crosses.
        let crossed = |view: f32, turn: f32| turn / (view.to_radians() / 2.0).tan();
        for view in [18.0, 12.0, 8.6, 4.0] {
            let scope = crossed(view, scaled(1.0, view, Some(1.0)));
            assert!((scope / crossed(ORDINARY_VIEW, 1.0) - 1.0).abs() < 1e-4, "{view}");
        }
        assert!((scaled(1.0, 8.6, Some(1.0)) - 0.161).abs() < 0.001);
    }

    #[test]
    fn ordinary_aiming_and_a_view_nobody_knows_keep_the_titles_scale() {
        for view in [0.0, 0.5, SCOPE_VIEW, 21.0, 35.0, 50.0, 75.0, f32::NAN, f32::INFINITY, -8.0] {
            assert_eq!(scaled(1.0, view, Some(2.0)), 1.0, "{view}");
            assert_eq!(scaled(0.6, view, Some(2.0)), 0.6, "{view}");
        }
    }

    #[test]
    fn a_title_scale_that_is_slower_already_stays() {
        assert_eq!(scaled(0.1, 8.6, Some(1.0)), 0.1);
        assert_eq!(scaled(1.0, 1.0, Some(1.0)), SLOWEST);
    }

    #[test]
    fn the_variable_turns_it_off_or_changes_the_speed() {
        assert_eq!(factor_of(None), Some(1.0));
        for off in ["0", "off", " OFF ", "no"] {
            assert_eq!(factor_of(Some(off)), None);
        }
        assert_eq!(factor_of(Some("0.5")), Some(0.5));
        for useless in ["", "fast", "NaN", "0.01", "9"] {
            assert_eq!(factor_of(Some(useless)), Some(1.0), "{useless}");
        }
        assert_eq!(scaled(1.0, 8.6, None), 1.0);
        assert!((scaled(1.0, 8.6, Some(0.5)) * 2.0 - scaled(1.0, 8.6, Some(1.0))).abs() < 1e-6);
    }
}
