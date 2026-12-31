//! Shallow water goes by the clock (`LARP_WATER_STEP=game`: a step of the engine's in every frame, as before).
//!
//! Waves at a beach and round things in shallow water are worked out by the card, one step in every frame, and each step is a thirtieth of a second whatever the frame took (+0xAA2A00: a number in the code, and once more
//! as an argument). That is right at 30 frames a second and too fast at any other rate. Here a step is as long as the time since the last one, and never longer than the engine's.
//! From LarpSandwich Native (`engine/water_step.rs`, GPL-3.0-or-later).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

/// A step of the engine's, in seconds.
const ENGINES: f32 = 1.0 / 30.0;
/// The call that has all waters take their step, once a frame; and in it for each water, those that are told how long it is: in `xmm3`, and by the address in `r9`.
const ALL: (usize, [u8; 5], usize) = (0x262_66F3, [0xE8, 0xF8, 0x1F, 0x85, 0x00], 0x2E7_86F0);
const BEGINS: (usize, [u8; 5], usize) = (0xAA_2A63, [0xE8, 0x88, 0xAA, 0xDE, 0xFF], 0x88_D4F0);
const STEPS: (usize, [u8; 5], usize) = (0xAA_2A9A, [0xE8, 0xA1, 0x02, 0x00, 0x00], 0xAA_2D40);

static STEP: AtomicU32 = AtomicU32::new(ENGINES.to_bits());
static ORIGINALS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// Time that has gone by and was not stepped yet.
struct Clock {
    last: Option<Instant>,
    owed: f32,
}

impl Clock {
    /// `gone` seconds later: how long the next step is. What is more than a step of the engine's is forgotten, as it is there.
    fn next(&mut self, gone: f32) -> f32 {
        self.owed = (self.owed + gone).min(ENGINES);
        std::mem::take(&mut self.owed).max(0.001)
    }
}

extern "system" fn all(waters: usize, list: usize) {
    static CLOCK: Mutex<Clock> = Mutex::new(Clock { last: None, owed: 0.0 });
    let now = Instant::now();
    let step = {
        let mut clock = CLOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let gone = clock.last.replace(now).map_or(ENGINES, |last| (now - last).as_secs_f32());
        clock.next(gone)
    };
    STEP.store(step.to_bits(), Relaxed);
    // SAFETY: the engine's function, with its own arguments.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize, usize)>(ORIGINALS[0].load(Relaxed))(waters, list) }
}

#[unsafe(naked)]
extern "system" fn begins() {
    core::arch::naked_asm!("movss xmm3, dword ptr [rip + {step}]", "jmp qword ptr [rip + {next} + 8]", step = sym STEP, next = sym ORIGINALS)
}

#[unsafe(naked)]
extern "system" fn steps() {
    core::arch::naked_asm!("mov eax, dword ptr [rip + {step}]", "mov dword ptr [r9], eax", "jmp qword ptr [rip + {next} + 16]", step = sym STEP, next = sym ORIGINALS)
}

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn put_in(base: usize) -> Result<(), String> {
    let calls = [ALL, BEGINS, STEPS];
    for (at, is, _) in calls {
        // SAFETY: in the mapped program.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, 5) } != is {
            return Err(format!("another code at +{at:#x}"));
        }
    }
    for (((at, is, to), original), ours) in calls.into_iter().zip(&ORIGINALS).zip([all as *const () as usize, begins as *const () as usize, steps as *const () as usize]) {
        original.store(base + to, Relaxed);
        // SAFETY: by contract; compared just now.
        unsafe { larp_loader::call_site(base + at, &is, ours) }.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// # Safety
/// As [`put_in`].
pub unsafe fn install(hash: &str, base: usize) {
    if hash != crate::poolfix::image::BUILD {
        return;
    }
    if std::env::var("LARP_WATER_STEP").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "game")) {
        return;
    }
    // SAFETY: by contract.
    match unsafe { put_in(base) } {
        Ok(()) => tracing::info!("shallow water: its waves go by the clock at any frame rate (LARP_WATER_STEP=game: a thirtieth of a second a frame)"),
        Err(why) => tracing::warn!("shallow water steps a thirtieth of a second a frame: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_water_takes_a_second_at_any_rate() {
        for fps in [30.0f32, 48.0, 60.0, 144.0] {
            let mut c = Clock { last: None, owed: 0.0 };
            let frames = (10.0 * fps) as u32;
            let by_time: f32 = (0..frames).map(|_| c.next(1.0 / fps)).sum();
            assert!((by_time - 10.0).abs() < 0.05, "{fps}: {by_time}");
        }
    }

    #[test]
    fn a_long_frame_takes_no_longer_step_than_the_engines() {
        let mut c = Clock { last: None, owed: 0.0 };
        assert_eq!(c.next(0.5), ENGINES);
        assert!(c.next(0.01) <= 0.0101);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn it_fits_the_program() {
        const SITES: [usize; 3] = [ALL.0, BEGINS.0, STEPS.0];
        let real = crate::real::Real::new();
        let were = SITES.map(|rva| real.get::<[u8; 5]>(rva));
        // SAFETY: a copy of the program, of which nothing runs.
        unsafe { install(crate::poolfix::image::BUILD, real.base) };
        for (rva, was) in SITES.into_iter().zip(were) {
            assert_ne!(real.get::<[u8; 5]>(rva), was, "title+{rva:#x} is as it was");
        }
    }
}
