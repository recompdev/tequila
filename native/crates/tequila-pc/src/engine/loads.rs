//! The loading screen does not hold up what it is there for (`LARP_LOADS_SOONER`).
//!
//! While the title loads, one thread draws the loading screen and goes on with the load in
//! between. Before each picture it asks whether it is time for one, and the title's answer waits:
//! two milliseconds asleep where more than that is left, and all of the rest awake. So the load
//! stands for most of a frame's time at every picture. Ours says at once that it is too early, and
//! the load goes on; the screen has its 60 pictures a second, whatever limit the player set.
//!
//! Only the call of the loading screen's own update is changed (`title+0x4fd1b20`, which nobody
//! gets past while no loading screen is there). The title's limiter has one other caller, which keeps
//! it. `LARP_LOADS_SOONER=0`: the title's answer here too.
//!
//! The title's sleep in there is one of the two by which `system/naps.rs` lets the main thread and
//! this one wake each other (`LARP_LOAD_HAND_OVER`). Ours is that sleep now, so it does the same:
//! else the main thread would sleep its whole time at every tick of the loading screen.
//!
//! From Mandy (6bbf8219, `crates/leonida-sooner/src/loads.rs`), which has it after PengVIn (2a07e65b,
//! `pengvin-game/src/loading.rs`) by way of KittenSX 0.0.13 (552a0a7); all GPL-3.0-or-later.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::engine::title_code::{self, Site};

/// The call of the limiter, and what is made of its answer: `test al, al; jne`, back to the load.
const ASKS: Site = Site { at: 0x4FD_1B5F, bytes: &[0xE8, 0xCC, 0xE9, 0x14, 0xFB, 0x84, 0xC0, 0x75, 0xD9] };
const ASKS_CALL: [u8; 5] = [0xE8, 0xCC, 0xE9, 0x14, 0xFB];
/// The limiter: it takes nothing, and answers 1 while it is too early.
const LIMITER: Site = Site { at: 0x12_0530, bytes: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0xC5, 0xF8, 0x29, 0x74, 0x24, 0x30] };
const SITES: [&Site; 2] = [&ASKS, &LIMITER];

/// From one picture of the loading screen to the next.
const PICTURE: Duration = Duration::from_micros(16_600);
/// Asleep before it is asked again: the threads that read and unpack want the processor.
const PAUSE_US: u32 = 100;

/// Whether it is too early for a picture that comes `now`, after the one at `last`.
fn early(last: &mut Option<Instant>, now: Instant) -> bool {
    let early = last.is_some_and(|last| now.saturating_duration_since(last) < PICTURE);
    if !early {
        *last = Some(now);
    }
    early
}

/// In place of the call of the title's limiter: 1, there is no picture yet.
extern "system" fn too_early() -> u8 {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let early = early(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), Instant::now());
    if early && !crate::system::naps::between_pictures(PAUSE_US) {
        std::thread::sleep(Duration::from_micros(PAUSE_US.into()));
    }
    u8::from(early)
}

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract; a direct call of the limiter, and ours takes and answers the same.
    unsafe {
        title_code::compare(base, &SITES)?;
        larp_loader::call_site(base + ASKS.at, &ASKS_CALL, too_early as *const () as usize).map_err(|e| e.to_string())
    }
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        "LARP_LOADS_SOONER",
        "a load does not wait for its loading screen's next picture",
        "it waits as the game has it",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_comes_sixty_times_a_second_and_nothing_waits_for_it() {
        let begin = Instant::now();
        let mut last = None;
        let pictures = (0..10_000).filter(|&n| !early(&mut last, begin + Duration::from_micros(100 * n))).count();
        assert!((59..=61).contains(&pictures), "{pictures} in a second");
        let asked = Instant::now();
        (0..10).for_each(|_| {
            too_early();
        });
        assert!(asked.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn the_call_is_that_of_the_limiter() {
        let distance = i32::from_le_bytes(ASKS_CALL[1..].try_into().unwrap());
        assert_eq!((ASKS.at + 5).wrapping_add_signed(distance as isize), LIMITER.at);
        assert_eq!(ASKS.bytes[..5], ASKS_CALL);
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        title_code::image::Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
