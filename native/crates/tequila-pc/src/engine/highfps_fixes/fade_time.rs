//! Fades take as long at any frame rate.
//!
//! Over all it may draw the title goes once a frame, on several threads. What was
//! just loaded gains a fixed part of its opacity (of 255) each time, and what is
//! taken away loses one. At 120 frames a second a fade is over in a quarter of
//! the time it has at 30, and looks like a pop.
//!
//! Before that work is handed out the title prepares the frame's numbers, once.
//! Ours works out the parts of this frame there; the two places use them.
//!
//! How long a fade is depends on who set the title's number:
//! - 51, the title's own: five frames of 1/30 s. It is the one for going, too.
//! - 17, with `LARP_FADE_IN` ([`super::super::fade_in`]): fifteen frames, which
//!   were chosen at 60 frames a second.
//!
//! The clock is the computer's: things load, and must appear, in a paused game.
//!
//! The places and the method are from EngineHook (GPL-3.0-or-later), written anew for Native.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::{Change, Place, TITLE_FRAME, image, place, put_in};

const PREPARE: Place = place(0x80_D268, &[0xE8, 0xB3, 0x9E, 0x64, 0x03]);
const PREPARE_TITLE: usize = 0x3E5_7120;
// add ecx, 51 (or 17); cmp ecx, edx; cmovb edx, ecx
const COMING: Place = place(0x262_865B, &[0x83, 0xC1, 0x33, 0x39, 0xD1, 0x0F, 0x42, 0xD1]);
const COMING_SLOWER: Place = place(0x262_865B, &[0x83, 0xC1, 0x11, 0x39, 0xD1, 0x0F, 0x42, 0xD1]);
// cmp ecx, 52; mov edx, 51; cmovae edx, ecx; add edx, -51
const GOING: Place = place(
    0x262_848C,
    &[0x83, 0xF9, 0x34, 0xBA, 0x33, 0, 0, 0, 0x0F, 0x43, 0xD1, 0x83, 0xC2, 0xCD],
);

const FULL: f32 = 255.0;
/// The most a frame changes: the title's own number.
const MOST: f32 = 51.0;
const TITLE_FADE: f32 = 5.0 * TITLE_FRAME;
const SLOWER_FADE: f32 = 15.0 / 60.0;

static COMES: AtomicU32 = AtomicU32::new(MOST as u32);
static GOES: AtomicU32 = AtomicU32::new(MOST as u32);
static TITLE: AtomicUsize = AtomicUsize::new(0);
static FADES: Mutex<Option<Fades>> = Mutex::new(None);

/// A fade of `seconds`, given out in whole numbers.
#[derive(Debug)]
struct Fade {
    seconds: f32,
    /// What the whole numbers so far are short of.
    short: f32,
}

impl Fade {
    const fn new(seconds: f32) -> Self {
        Fade { seconds, short: 0.0 }
    }

    /// The part for a frame of `time` seconds.
    fn part(&mut self, time: f32) -> u32 {
        let due = FULL * time / self.seconds + self.short;
        if !(due < MOST - 0.01) {
            self.short = 0.0;
            return MOST as u32;
        }
        let part = due.round().max(0.0);
        self.short = due - part;
        part as u32
    }
}

struct Fades {
    last: Instant,
    comes: Fade,
    goes: Fade,
}

extern "system" fn prepare() {
    if let Some(fades) = &mut *FADES.lock().unwrap_or_else(PoisonError::into_inner) {
        let now = Instant::now();
        let time = now.duration_since(std::mem::replace(&mut fades.last, now)).as_secs_f32();
        COMES.store(fades.comes.part(time), Relaxed);
        GOES.store(fades.goes.part(time), Relaxed);
    }
    // SAFETY: the title's function, which takes nothing and gives nothing.
    unsafe { std::mem::transmute::<usize, extern "system" fn()>(TITLE.load(Relaxed))() }
}

/// `ecx` is the opacity and `edx` where it goes. The new one is left in `edx`.
#[unsafe(naked)]
extern "system" fn coming() {
    core::arch::naked_asm!(
        "add ecx, dword ptr [rip + {part}]",
        "cmp ecx, edx",
        "cmovb edx, ecx",
        "ret",
        part = sym COMES,
    )
}

/// `ecx` is the opacity. The new one, not below nought, is left in `edx`.
#[unsafe(naked)]
extern "system" fn going() {
    core::arch::naked_asm!(
        "xor edx, edx",
        "sub ecx, dword ptr [rip + {part}]",
        "cmovae edx, ecx",
        "ret",
        part = sym GOES,
    )
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let slower = image::matches(base, COMING_SLOWER.at, COMING_SLOWER.bytes);
    let (comes, seconds) = if slower { (COMING_SLOWER, SLOWER_FADE) } else { (COMING, TITLE_FADE) };
    TITLE.store(base + PREPARE_TITLE, Relaxed);
    *FADES.lock().unwrap_or_else(PoisonError::into_inner) = Some(Fades {
        last: Instant::now(),
        comes: Fade::new(seconds),
        goes: Fade::new(TITLE_FADE),
    });
    let changes = [
        (PREPARE, Change::Call(prepare as *const () as usize)),
        (comes, Change::Inline(coming as *const () as usize)),
        (GOING, Change::Inline(going as *const () as usize)),
    ];
    // SAFETY: by contract. Behind both inline places the code meets and reads
    // `edx` alone of the two registers they use.
    unsafe { put_in(base, &[], &changes) }
}

#[cfg(test)]
pub(super) const PLACES: &[Place] = &[PREPARE, COMING, GOING];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_is_as_long_at_any_rate() {
        for seconds in [TITLE_FADE, SLOWER_FADE] {
            for rate in [30.0f32, 48.0, 60.0, 90.0, 144.0, 240.0, 1000.0] {
                let mut fade = Fade::new(seconds);
                let (mut opacity, mut frames) = (0, 0);
                while opacity < 255 {
                    opacity += fade.part(1.0 / rate);
                    frames += 1;
                }
                let took = frames as f32 / rate;
                assert!((took - seconds).abs() <= 1.0 / rate, "{rate}: {took} s for {seconds}");
            }
        }
    }

    #[test]
    fn the_titles_own_number_stands_at_thirty_and_below() {
        let mut fade = Fade::new(TITLE_FADE);
        for time in [1.0 / 30.0, 0.0334, 0.05, 2.0, f32::INFINITY, f32::NAN] {
            assert_eq!(fade.part(time), 51, "{time}");
        }
        // And the slower one at the rate it was chosen for.
        let mut slower = Fade::new(SLOWER_FADE);
        assert!((0..60).all(|_| slower.part(1.0 / 60.0) == 17));
        assert_eq!(slower.part(0.5), 51, "a hitch is no pop");
    }

    #[test]
    fn the_two_places_do_the_titles_sums() {
        /// The places' registers in those of a function.
        #[unsafe(naked)]
        extern "system" fn call(_opacity: u32, _to: u32, _place: usize) -> u32 {
            core::arch::naked_asm!("sub rsp, 40", "call r8", "mov eax, edx", "add rsp, 40", "ret")
        }
        for part in [3, 17, 51] {
            COMES.store(part, Relaxed);
            GOES.store(part, Relaxed);
            for opacity in 0..=255u32 {
                for to in [255, 200, opacity] {
                    let comes = call(opacity, to, coming as *const () as usize);
                    assert_eq!(comes, (opacity + part).min(to));
                }
                let goes = call(opacity, 255, going as *const () as usize);
                assert_eq!(goes, opacity.saturating_sub(part));
            }
        }
        COMES.store(51, Relaxed);
        GOES.store(51, Relaxed);
    }
}
