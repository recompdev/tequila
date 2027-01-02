//! What scripts leave behind when a session ends is collected until nothing is left (`LARP_SCRIPT_END`).
//!
//! At the end of a session (`sub_1429DFAF0`: another save, back to the story) the title lets go of its scripts, collects what they held, and takes
//! down the pools of their objects, with `int3` for a pool that still has one. A collection first keeps, for those that have a finalizer, all that
//! they reach, and sweeps the pools after: so what they reach goes with the next collection only. The title's function says whether a finalizer ran,
//! and in other places it is called again until none did; at the end of a session it is called once.
//!
//! It is called until none ran there too, [`MOST`] times at most. On by default; `LARP_SCRIPT_END=0` leaves the one call.
//!
//! From Bedrock (`apps/larp/src/guards/scripts.rs`, commit 420813b, GPL-3.0-or-later), after PengVIn v0.3.2 (`d3d6687`, joshdude, GPL-3.0-or-later,
//! `crates/pengvin-game/src/script_shutdown_gc.rs`). PengVIn also empties a list of calls scripts wait for: Bedrock found nothing in the title's code
//! that shows it can hold one by then, so that is left out here as well.
use std::sync::atomic::{AtomicUsize, Ordering};

use super::title_code::{self, Site};

const SWITCH: &str = "LARP_SCRIPT_END";

/// `() -> bool`: a collection, then the finalizers; whether one ran. (`sub rsp,28h; mov ecx,1; xor edx,edx; call; call; nop; add rsp,28h; jmp`: what
/// it takes and what it returns.)
const COLLECT: Site = Site {
    at: 0x404_6C20,
    bytes: &[
        0x48, 0x83, 0xEC, 0x28, 0xB9, 0x01, 0x00, 0x00, 0x00, 0x31, 0xD2, 0xE8, 0xC0, 0xEB, 0x9B, 0xFC, 0xE8, 0xBB, 0x64, 0xC9, 0xFC, 0x90, 0x48, 0x83, 0xC4,
        0x28, 0xE9, 0x71, 0x9C, 0xD1, 0xFD,
    ],
};
/// The call of it at the end of a session.
const CALL: usize = 0x29D_FB69;
const CALL_IS: [u8; 5] = [0xE8, 0xB2, 0x70, 0x66, 0x01];
/// `call COLLECT; test al,al; jne`: one of the places that call it until none did.
const AGAIN: Site = Site { at: 0x29D_FF17, bytes: &[0xE8, 0x04, 0x6D, 0x66, 0x01, 0x84, 0xC0, 0x75, 0xF7] };

const SITES: [&Site; 6] = [
    &COLLECT,
    // and r15b,1; mov eax,r15d: whether a finalizer ran
    &Site { at: 0x1D6_09BB, bytes: &[0x41, 0x80, 0xE7, 0x01, 0x44, 0x89, 0xF8] },
    &AGAIN,
    // mov ecx,8; call; call: before it, at the end of a session
    &Site { at: 0x29D_FB5A, bytes: &[0xB9, 0x08, 0x00, 0x00, 0x00, 0xE8, 0x7C, 0x94, 0x85, 0xFF, 0xE8, 0x77, 0x62, 0xFF, 0xFF] },
    &Site { at: CALL, bytes: &CALL_IS },
    // call: takes the pools down behind it, with no look at what it returned
    &Site { at: 0x29D_FB6E, bytes: &[0xE8, 0xBD, 0x92, 0x42, 0x01] },
];

/// Finalizers that make work for each other without end would hold the session here: the title's own ending is better.
const MOST: u32 = 64;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// `again` until it says no, [`MOST`] times at most: how often, and whether it said no.
fn until_none(mut again: impl FnMut() -> bool) -> (u32, bool) {
    for calls in 1..=MOST {
        if !again() {
            return (calls, true);
        }
    }
    (MOST, false)
}

/// In place of the title's call.
unsafe extern "system" fn collect() -> bool {
    let at = BASE.load(Ordering::Relaxed) + COLLECT.at;
    // SAFETY: the title's function, on the thread and in the place it calls it from.
    let (collections, done) = until_none(|| unsafe { std::mem::transmute::<usize, unsafe extern "system" fn() -> bool>(at)() });
    if done {
        tracing::info!("the engine: a session ends: nothing of its scripts is left after {collections} collections");
    } else {
        tracing::warn!("the engine: a session ends and its scripts still leave something after {collections} collections: the game may end itself now");
    }
    !done
}

/// # Safety
/// `base` is where the program of this build is mapped, and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: compared first: a call without arguments, for a function of the same kind.
    unsafe {
        title_code::compare(base, &SITES)?;
        BASE.store(base, Ordering::Relaxed);
        larp_loader::call_site(base + CALL, &CALL_IS, collect as *const () as usize).map_err(|e| e.to_string())
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let without = "the game can end itself as a session ends";
    // SAFETY: by contract.
    title_code::guard(SWITCH, "scripts collected until nothing is left as a session ends", without, || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    #[test]
    fn it_collects_until_no_finalizer_ran() {
        for ran in [0, 1, 5] {
            let mut left = ran;
            let more = || {
                left -= 1;
                left >= 0
            };
            assert_eq!(until_none(more), (ran as u32 + 1, true));
        }
        let mut calls = 0;
        let endless = || {
            calls += 1;
            true
        };
        assert_eq!(until_none(endless), (MOST, false));
        assert_eq!(calls, MOST);
    }

    #[test]
    fn the_calls_name_the_function() {
        for (at, bytes) in [(CALL, &CALL_IS[..]), (AGAIN.at, AGAIN.bytes)] {
            let displacement = i32::from_le_bytes(bytes[1..5].try_into().unwrap());
            assert_eq!((at + 5).wrapping_add_signed(displacement as isize), COLLECT.at);
        }
    }

    #[test]
    fn a_session_that_ends_goes_through_ours_and_other_code_changes_nothing() {
        let image = Image::new(&SITES);
        image.refuses_other_code(&SITES, place);
        // SAFETY: memory of this test, whose code does not run.
        unsafe { place(image.base) }.unwrap();
        let now = image.read(CALL, 5);
        assert!(now[0] == 0xE8 && now != CALL_IS);
    }
}
