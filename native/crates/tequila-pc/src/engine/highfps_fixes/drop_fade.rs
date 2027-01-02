//! The drops of rain on wet surfaces stay as long at any frame rate.
//!
//! One program of the card keeps the drops in four small textures of 8 bits. Each
//! time it runs it takes a fifth of what is there (3 % in two of them) and one
//! step of 1/255 at the least, lets the rest run down a little, and adds the new
//! drops, which change with the time of the game. The title runs it in every
//! frame, so at 120 frames a second a drop is gone in a quarter of its time.
//!
//! No other numbers mend that: the least step is in the program. So the program
//! runs as often as at 30 frames a second. In the frames between the textures
//! stay as they are, as the title leaves them itself while the game is paused.
//! New drops are there for a quarter of a second or more, so none is missed.
//!
//! The places and the method are from EngineHook (GPL-3.0-or-later), written anew for Native.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::beat::Beat;
use super::{Change, Place, TITLE_FRAME, place, put_in};

const RUN: Place = place(0x15B_4D88, &[0xE8, 0x13, 0x67, 0xFE, 0x01]);
const RUN_TITLE: usize = 0x359_B4A0;
/// The start of the title's function: whether the drops are on, whether their
/// texture is there, whether the game stands, and the note that it ran or not.
const ASKS: Place = place(
    0x359_B4A7,
    &[
        0x80, 0x3D, 0x1A, 0x44, 0x1D, 0x05, 0x01, 0x75, 0x13, // cmp byte [on], 1; jne
        0x48, 0x83, 0x3D, 0x98, 0x3D, 0x1D, 0x05, 0x00, 0x74, 0x09, // cmp qword [texture], 0; je
        0x80, 0x3D, 0x8B, 0x44, 0x1D, 0x05, 0x01, 0x75, 0x0F, // cmp byte [stands], 1; jne
        0xC6, 0x05, 0x76, 0x44, 0x1D, 0x05, 0x00, // mov byte [ran], 0
    ],
);
const ON: usize = 0x876_F8C8;
const TEXTURE: usize = 0x876_F250;
const STANDS: usize = 0x876_F94C;
const RAN: usize = 0x876_F940;
/// `mov eax, [fresh]`: how long the textures are still filled anew. The title
/// counts it down to -1 and has the program fill them while it is not.
const COUNTS: Place = place(0xC5_727A, &[0x8B, 0x05, 0xBC, 0x86, 0xB1, 0x07]);
const FRESH: usize = 0x876_F93C;

static BASE: AtomicUsize = AtomicUsize::new(0);
static DROPS: Mutex<Option<Drops>> = Mutex::new(None);

/// What the title says of its drops in this frame.
#[derive(Clone, Copy, Debug)]
struct State {
    /// The title would run the program.
    runs: bool,
    /// It ran in the last frame, and the textures are not filled anew.
    settled: bool,
}

#[derive(Debug)]
struct Drops {
    last: Instant,
    beat: Beat,
}

impl Drops {
    /// Whether this frame leaves the textures as they are.
    fn rest(&mut self, state: State, now: Instant) -> bool {
        let time = now.saturating_duration_since(std::mem::replace(&mut self.last, now));
        if !state.runs || !state.settled {
            self.beat = Beat::default();
            return false;
        }
        !self.beat.ends(time.as_secs_f32())
    }
}

/// # Safety
/// The title is mapped at `base` and its places were compared.
unsafe fn state(base: usize) -> State {
    // SAFETY: variables of the title, which its function reads in this frame.
    unsafe {
        let byte = |at: usize| ((base + at) as *const u8).read_volatile();
        let texture = ((base + TEXTURE) as *const usize).read_volatile();
        State {
            runs: byte(ON) == 1 && texture != 0 && byte(STANDS) != 1,
            settled: byte(RAN) == 1 && ((base + FRESH) as *const i32).read_volatile() < 0,
        }
    }
}

extern "system" fn run() {
    let base = BASE.load(Relaxed);
    // SAFETY: placed only after the comparison.
    let state = unsafe { state(base) };
    let rests = DROPS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
        .is_some_and(|drops| drops.rest(state, Instant::now()));
    if !rests {
        // SAFETY: the title's function, which takes nothing and gives nothing.
        unsafe { std::mem::transmute::<usize, extern "system" fn()>(base + RUN_TITLE)() }
    }
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    BASE.store(base, Relaxed);
    let before = Instant::now() - std::time::Duration::from_secs_f32(TITLE_FRAME);
    *DROPS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Drops {
        last: before,
        beat: Beat::default(),
    });
    // SAFETY: by contract.
    unsafe { put_in(base, &[ASKS, COUNTS], &[(RUN, Change::Call(run as *const () as usize))]) }
}

#[cfg(test)]
pub(super) const PLACES: &[Place] = &[RUN, ASKS, COUNTS];

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const SETTLED: State = State { runs: true, settled: true };

    fn drops(now: Instant) -> Drops {
        Drops { last: now, beat: Beat::default() }
    }

    /// Seconds until a full drop is gone, as the program fades it.
    fn lasts(kept: f32, rate: f32) -> f32 {
        let mut now = Instant::now();
        let (mut drops, mut there, mut frames) = (drops(now), 255.0f32, 0);
        while there > 0.0 {
            now += Duration::from_secs_f32(1.0 / rate);
            frames += 1;
            if !drops.rest(SETTLED, now) {
                there = (there * kept).min(there - 1.0).round();
            }
        }
        frames as f32 / rate
    }

    #[test]
    fn a_drop_is_there_as_long_at_any_rate() {
        for kept in [0.8, 0.97] {
            for rate in [31.0, 45.0, 60.0, 120.0, 144.0, 240.0, 1000.0] {
                let (ours, title) = (lasts(kept, rate), lasts(kept, 30.0));
                assert!((ours - title).abs() < 0.04, "{kept} at {rate}: {ours} s for {title}");
            }
        }
    }

    #[test]
    fn a_frame_the_title_decides_on_is_its_own() {
        let mut now = Instant::now();
        let mut drops = drops(now);
        for state in [
            State { runs: false, settled: true },
            State { runs: true, settled: false },
            State { runs: false, settled: false },
        ] {
            for _ in 0..50 {
                now += Duration::from_millis(1);
                assert!(!drops.rest(state, now), "{state:?}");
            }
        }
        now += Duration::from_millis(1);
        assert!(drops.rest(SETTLED, now));
    }

    #[test]
    fn the_variables_are_those_the_title_names() {
        let named = |place: Place, operand: usize, behind: usize| {
            let by = i32::from_le_bytes(place.bytes[operand..operand + 4].try_into().unwrap());
            (place.at + behind).checked_add_signed(by as isize).unwrap()
        };
        assert_eq!(named(ASKS, 2, 7), ON);
        assert_eq!(named(ASKS, 12, 17), TEXTURE);
        assert_eq!(named(ASKS, 21, 26), STANDS);
        assert_eq!(named(ASKS, 30, 35), RAN);
        assert_eq!(named(COUNTS, 2, 6), FRESH);
        assert_eq!(named(RUN, 1, 5), RUN_TITLE);
    }
}
