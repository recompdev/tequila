//! The frame rate that the game tells its scripts.
//!
//! One of the commands a script of the game has (title+0x3E87E6E) answers how many frames a second the title runs for. On a
//! console that is 30, 40 or 60. Here it is the player's limit, 240 perhaps, or 1,000 without one, whatever the PC really does.
//! A script that turns seconds into frames by this number waits many times too long then. So they hear 60 at most, the fastest
//! of the title's own modes, and what is below that as it is. The rate itself stays as it was asked for, and so does the answer
//! to the title's other question for it (+0x234497), which only asks whether it is 40, or 60 and more.
//!
//! From Coroq by the Coroq contributors (`title_opt/clock.rs`, dd078818, GPL-3.0-or-later). Brought to this engine by Suspect
//! on 2026-12-25, with its own switch and test. `LARP_SCRIPT_RATE=0` gives the title's own answer back.
//!
//! From Suspect Classic (`apps/suspect/src/script_rate.rs`), where the title is the game, on 2026-12-28 (Suspect Native 7233a6a6,
//! `native/features.patch`, `engine/script_rate.rs`). That tells a limit up to 300 as it is; 60 for all above it is as in Coroq.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use crate::engine::title_code::{self, Site};

const ASK_CALL: [u8; 5] = [0xE8, 0x5D, 0x77, 0x02, 0x00];
/// The command: it calls [`RATE`] and writes the answer, made 64 bits wide, where the script wants it.
const ASK: Site = Site {
    at: 0x3E8_7E6E,
    bytes: &[0xE8, 0x5D, 0x77, 0x02, 0x00, 0x48, 0x8B, 0x4E, 0x08, 0x48, 0x98, 0x48, 0x89, 0x01],
};
/// The title's function that answers the rate it runs for: a million over the length of its frame in microseconds.
const RATE: Site = Site { at: 0x3EA_F5D0, bytes: &[0x8B, 0x05, 0xD6, 0x8E, 0xA4, 0x05, 0xC5, 0xFA, 0x10, 0x0D, 0x36, 0xA8, 0x2A, 0x02] };
const SITES: [&Site; 2] = [&ASK, &RATE];
const FASTEST_MODE: i32 = 60;

/// The address of the title's function, set before the hook goes in.
static OWN: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn rate() -> i32 {
    static SAID: AtomicBool = AtomicBool::new(false);
    // SAFETY: the function the compared call went to: no arguments, a number back.
    let asked = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn() -> i32>(OWN.load(Relaxed))() };
    let told = asked.min(FASTEST_MODE);
    if !SAID.swap(true, Relaxed) {
        tracing::info!("script rate: a script asked for the frame rate and was told {told}; the title runs for {asked}");
    }
    told
}

/// # Safety
/// `base` is the mapped image of the build, before any title thread runs.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by the contract.
    unsafe { title_code::compare(base, &SITES) }?;
    OWN.store(base + RATE.at, Relaxed);
    // SAFETY: a direct call of the title's function, compared above; ours takes and answers the same.
    unsafe { larp_loader::call_site(base + ASK.at, &ASK_CALL, rate as *const () as usize) }.map_err(|e| e.to_string())
}

/// Puts the hook in the image at `base`. Call once, before the title runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        "LARP_SCRIPT_RATE",
        "script frame rate",
        "scripts are told the frame-rate limit, 1,000 frames a second without one",
        // SAFETY: the mapped image of the build, before any title thread runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_is_that_of_the_function() {
        let distance = i32::from_le_bytes(ASK_CALL[1..].try_into().unwrap());
        assert_eq!((ASK.at + 5).wrapping_add_signed(distance as isize), RATE.at);
        assert_eq!(ASK.bytes[..5], ASK_CALL);
    }

    #[test]
    fn scripts_hear_the_fastest_mode_at_most() {
        use crate::engine::title_code::image::Image;
        let image = Image::new(&SITES);
        // push rsi; sub rsp, 20h; mov rsi, rcx; the command; add rsp, 20h; pop rsi; ret
        image.write(ASK.at - 8, &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE]);
        image.write(ASK.at + ASK.bytes.len(), &[0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3]);
        let told = |asked: u32| {
            let [a, b, c, d] = asked.to_le_bytes();
            image.write(RATE.at, &[0xB8, a, b, c, d, 0xC3]); // mov eax, asked; ret
            let mut answer = i64::MIN;
            let call = [0, &raw mut answer as usize];
            // SAFETY: the code written above, given what the title gives its commands.
            unsafe {
                std::mem::transmute::<usize, unsafe extern "system" fn(*const usize)>(image.base + ASK.at - 8)(call.as_ptr());
            }
            answer
        };
        assert_eq!([30, 60, 1000].map(told), [30, 60, 1000]);
        image.write(RATE.at, RATE.bytes);
        // SAFETY: the test's own image.
        unsafe { place(image.base) }.unwrap();
        assert_eq!([0, 30, 40, 60, 61, 120, 240, 1000].map(told), [0, 30, 40, 60, 60, 60, 60, 60]);
        image.write(RATE.at, RATE.bytes);
        // SAFETY: as above.
        assert!(unsafe { place(image.base) }.is_err(), "placed once");
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        crate::engine::title_code::image::Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
