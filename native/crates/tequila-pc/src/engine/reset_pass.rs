//! A pass the title makes again only where what it is made from is there (`LARP_RESET_PASS`).
//!
//! A setting that makes the renderer's textures again (the upscaler, the render size, a quality level) has the title
//! run its frame reset: 48 callbacks, one behind another. One makes a pass's states again from the pass's render target and
//! its effect and reads through both without a look: with either missing at that moment the title ended at +0x577D480.
//!
//! The callback is left out then. The pass keeps the states it had, which go by the target's format and not by its size, and
//! the next reset makes them again.
//!
//! It only acts where the title would end. `LARP_RESET_PASS=0` leaves the title's callback.
//!
//! From Mandy (6bbf8219, `apps/leonida/src/reset_pass.rs`, GPL-3.0-or-later). The bytes are written out here.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::engine::title_code::{self, Site};

/// The callback: `push r14; push rsi; push rdi; push rbp`.
const CALLBACK: Site = Site { at: 0x577_D3C0, bytes: &[0x41, 0x56, 0x56, 0x57, 0x55] };
/// Where it loads the pointer to the effect (`mov rsi, [rip+..]`), and the function that answers the one to the target
/// (`mov rax, [rip+..]; ret`).
const EFFECT: Site = Site { at: 0x577_D44D, bytes: &[0x48, 0x8B, 0x35, 0x94, 0x8B, 0xE9, 0x02] };
const TARGET: Site = Site { at: 0x577_D590, bytes: &[0x48, 0x8B, 0x05, 0x79, 0xA0, 0x41, 0x02, 0xC3] };
const SITES: [&Site; 3] = [&CALLBACK, &EFFECT, &TARGET];
/// Those two pointers.
const TARGET_AT: usize = 0x7B9_7610;
const EFFECT_AT: usize = 0x861_5FE8;

/// The callback as it was.
static PASS: AtomicUsize = AtomicUsize::new(0);
/// Where the title keeps the pointers to the pass's target and to its effect.
static POINTERS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// Whether both are there. (None are known before the hook is placed: the title then does as it always did.)
fn there(pointers: &[AtomicUsize; 2]) -> bool {
    pointers.iter().map(|p| p.load(Ordering::Acquire)).all(|at| {
        // SAFETY: a global of the title's image, which stays mapped; its threads write it, so it is read once.
        at == 0 || unsafe { (at as *const usize).read_volatile() } != 0
    })
}

extern "system" fn made_again() {
    if !there(&POINTERS) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!("the engine: frame reset: a pass is not made again, its render target or its effect is not there; it keeps what it had (said once)");
        });
        return;
    }
    // SAFETY: what the detour stored before this could be reached: the callback as it was, which takes nothing.
    let title: extern "system" fn() = unsafe { std::mem::transmute(PASS.load(Ordering::Acquire)) };
    title();
}

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &SITES) }?;
    for (place, at) in POINTERS.iter().zip([TARGET_AT, EFFECT_AT]) {
        place.store(base + at, Ordering::Release);
    }
    // SAFETY: a function of this image, compared above, that takes nothing: whole instructions without a relative operand.
    unsafe { larp_loader::detour(base + CALLBACK.at, CALLBACK.bytes, &[], made_again as *const () as usize, &PASS) }.map_err(|e| e.to_string())
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        "LARP_RESET_PASS",
        "a pass of the frame reset is made again only where it can be",
        "a change of the upscaler or the render size can end the game at +0x577d480",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pass_is_made_again_only_with_both() {
        for (values, made) in [([1usize, 1], true), ([0, 1], false), ([1, 0], false), ([0, 0], false)] {
            let pointers = [0, 1].map(|i| AtomicUsize::new(&raw const values[i] as usize));
            assert_eq!(there(&pointers), made, "{values:?}");
        }
        assert!(there(&[const { AtomicUsize::new(0) }; 2]), "nothing known of them");
    }

    #[test]
    fn the_pointers_are_those_the_code_loads() {
        for (site, at) in [(&TARGET, TARGET_AT), (&EFFECT, EFFECT_AT)] {
            let distance = i32::from_le_bytes(site.bytes[3..7].try_into().unwrap());
            assert_eq!((site.at + 7).wrapping_add_signed(distance as isize), at);
        }
    }

    /// The callback through its detour, in an image: a made-up one that counts up what the target's pointer names.
    #[test]
    fn the_callback_runs_only_with_both() {
        let image = title_code::image::Image::new(&SITES);
        // pop rbp; pop rdi; pop rsi; pop r14; mov rax, [rip+..the target's pointer]; inc dword [rax]; ret
        let rest = CALLBACK.at + CALLBACK.bytes.len();
        let distance = (TARGET_AT as i64 - (rest + 5 + 7) as i64) as i32;
        let mut code = vec![0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0x48, 0x8B, 0x05];
        code.extend(distance.to_le_bytes());
        code.extend([0xFF, 0x00, 0xC3]);
        image.write(rest, &code);
        let mut runs = 0u32;
        let target = &raw mut runs as usize;
        // SAFETY: the test's own image.
        unsafe { place(image.base) }.unwrap();
        // SAFETY: the callback above behind its detour.
        let reset: extern "system" fn() = unsafe { std::mem::transmute(image.base + CALLBACK.at) };
        for (target, effect, expected) in [(target, 0, 0), (0, 1, 0), (target, 1, 1), (0, 0, 1), (target, 1, 2)] {
            image.write(TARGET_AT, &target.to_le_bytes());
            image.write(EFFECT_AT, &usize::to_le_bytes(effect));
            reset();
            // SAFETY: only the callback writes it.
            assert_eq!(unsafe { (&raw const runs).read_volatile() }, expected, "{target:#x} {effect}");
        }
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        title_code::image::Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
