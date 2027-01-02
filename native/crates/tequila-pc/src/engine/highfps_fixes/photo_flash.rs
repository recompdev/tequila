//! A photo of the phone's camera is taken once its flash has faded.
//!
//! The camera starts a white flash and orders the photo in the same update. The
//! order then goes one step on in each frame, some eight of them, until the
//! picture is copied, with what is left of the flash over it. That is 270 ms at
//! 30 frames a second, when the flash is gone. At 120 it is 70 ms, and the photo
//! comes out with a white veil.
//!
//! The title's function for the copy asks whether a photo was ordered, and goes on
//! with the picture or with nothing. While white lies over the picture ours goes
//! on with nothing, as in a frame without an order. The order stands, and the next
//! frame asks again.
//!
//! The places and the method are from EngineHook (GPL-3.0-or-later), written anew for Native.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Change, Place, place, put_in};

const COPY: Place = place(0x17C_1B25, &[0xE8, 0xA6, 0xE9, 0x0F, 0x01]);
const COPY_TITLE: usize = 0x28C_04D0;
/// How much white the pass lays over the picture, as the pass itself reads it:
/// `vmovss xmm2, [rdi + 0x10FF0]`.
const WHITE: Place = place(0x17C_1AAA, &[0xC5, 0xFA, 0x10, 0x97, 0xF0, 0x0F, 0x01, 0x00]);
const WHITE_AT: u32 = 0x1_0FF0;
/// `mov rcx, [rsi + 8]; jmp; xor ecx, ecx; …; jmp`: the title going on with the
/// picture or with nothing, to the function behind it.
const GOES_ON: Place = place(
    0x28C_0502,
    &[
        0x48, 0x8B, 0x4E, 0x08, 0xEB, 0x02, 0x31, 0xC9, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xE9, 0x0C, 0, 0, 0,
    ],
);
const NEXT_TITLE: usize = 0x28C_0520;
const NEXT: Place = place(NEXT_TITLE, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53]);

/// Half of a step of an 8-bit picture is not seen.
const SEEN: f32 = 0.5 / 255.0;
/// Something else that is white may stay, so no photo waits for longer.
const LONGEST: Duration = Duration::from_secs(1);

static BASE: AtomicUsize = AtomicUsize::new(0);
static FLASH: Mutex<Flash> = Mutex::new(Flash { since: None });

#[derive(Debug)]
struct Flash {
    /// Since when there is white over the picture.
    since: Option<Instant>,
}

impl Flash {
    /// Whether a photo has to wait for the white to go.
    fn holds(&mut self, white: f32, now: Instant) -> bool {
        // (What is no number holds nothing.)
        if white.is_nan() || white < SEEN {
            self.since = None;
            return false;
        }
        now.saturating_duration_since(*self.since.get_or_insert(now)) < LONGEST
    }
}

/// In the place of the pass's call: `rdi` is the pass's state.
#[unsafe(naked)]
extern "system" fn copy() {
    core::arch::naked_asm!("lea rdx, [rdi + {white}]", "jmp {ours}", white = const WHITE_AT, ours = sym copy_unless_white)
}

unsafe extern "system" fn copy_unless_white(picture: usize, white: *const f32) -> u64 {
    // SAFETY: the pass read the same place a moment ago.
    let white = unsafe { white.read() };
    let holds = FLASH.lock().unwrap_or_else(PoisonError::into_inner).holds(white, Instant::now());
    let (next, what) = if holds { (NEXT_TITLE, 0) } else { (COPY_TITLE, picture) };
    // SAFETY: both are the title's, take one pointer, and the one of them goes on
    // to the other with nought where there is nothing to copy.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> u64>(BASE.load(Relaxed) + next)(what) }
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    BASE.store(base, Relaxed);
    // SAFETY: by contract.
    unsafe { put_in(base, &[WHITE, GOES_ON, NEXT], &[(COPY, Change::Call(copy as *const () as usize))]) }
}

#[cfg(test)]
pub(super) const PLACES: &[Place] = &[COPY, WHITE, GOES_ON, NEXT];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_waits_for_its_flash_and_not_for_ever() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut flash = Flash { since: None };
        assert!(!flash.holds(0.0, at(0)), "no flash");
        for (ms, white) in [(0, 1.0), (100, 0.6), (200, 0.01)] {
            assert!(flash.holds(white, at(ms)), "{white}");
        }
        assert!(!flash.holds(0.0, at(210)), "the flash is gone");
        // Another one has its own time.
        assert!(flash.holds(1.0, at(5000)));
        assert!(flash.holds(1.0, at(5999)));
        assert!(!flash.holds(1.0, at(6000)), "what stays white is no flash");
        assert!(!flash.holds(f32::NAN, at(6001)));
    }

    #[test]
    fn the_place_read_is_the_one_the_pass_reads() {
        assert_eq!(WHITE.bytes[4..], WHITE_AT.to_le_bytes());
        let after = COPY.at + 5 + i32::from_le_bytes(COPY.bytes[1..].try_into().unwrap()) as usize;
        assert_eq!(after, COPY_TITLE);
        let jump = GOES_ON.bytes.last_chunk().copied().map(i32::from_le_bytes).unwrap();
        assert_eq!(GOES_ON.at + GOES_ON.bytes.len() + jump as usize, NEXT_TITLE);
    }
}
