//! Countdowns that go slow at a high frame rate.
//!
//! The engine's clocks count whole milliseconds. What a frame takes beyond them a clock keeps and gives to the next frame, so that its own time is right.
//! But how many milliseconds the frame took it notes for others without that: 16 of every 16.67 at 60 frames a second, 6 of 6.94 at 144. What
//! counts down by the note is 4 hundredths slow at 60, 14 at 144.
//!
//! The note is what the clock itself went on by now. Every clock that goes by this function (+0x2226040) gets it, so
//! whoever reads a frame's whole milliseconds from one of them gets the right sum; the frame's time as a fraction stays as it was. While the clock at
//! +0xA958358 stands, a copy of the code at +0x22268B6 writes its note instead; that one stays as the engine has it.
//!
//! Found and mended by Voidopcode (Vilocity, commit cf3f0dae, GPL-3.0-or-later); from vodka-continued #706, `apps/larp/src/countdown_carry.rs`.
//! `LARP_COUNTDOWN_CARRY=0`: as the engine has it.

/// Where the frame's milliseconds are made without the rest (`edx`; those with it are in `eax`), and noted.
const AT: usize = 0x0222_60EA;
const HAS: [u8; 20] = [
    0xC4, 0xE1, 0xFA, 0x2C, 0xD1, // vcvttss2si rdx, xmm1
    0xC5, 0xFA, 0x10, 0x0D, 0xE1, 0x0D, 0xDA, 0x03, // vmovss xmm1, [1.0]
    0x89, 0x51, 0x10, // mov [rcx+10h], edx
    0xC5, 0xF2, 0x5E, 0xC0, // vdivss xmm0, xmm1, xmm0
];
/// The note, at +0x22260F7.
const NOTE: usize = 13;
const GETS: [u8; 20] = {
    let mut to = HAS;
    to[NOTE + 1] = 0x41; // mov [rcx+10h], eax
    to
};

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    // SAFETY: by contract; the bytes are compared.
    unsafe { super::mend(base, "LARP_COUNTDOWN_CARRY", AT, &HAS, &GETS, "the milliseconds countdowns go by") };
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    /// What a minute at 60 frames a second comes to by the note that `bytes` make.
    fn minute(bytes: &[u8; 20]) -> u32 {
        // mov eax, edx; mov edx, r8d; the note; ret
        let code = [&[0x89, 0xD0, 0x44, 0x89, 0xC2], &bytes[super::NOTE..][..3], &[0xC3]].concat();
        // SAFETY: a page of our own with the code above, which writes to the clock it is given.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            page.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
            let note: extern "system" fn(*mut [u32; 8], u32, u32) = std::mem::transmute(page);
            let (mut rest, mut counted) = (0f32, 0);
            for _ in 0..60 * 60 {
                let ms = (rest * 0.001 + 1.0 / 60.0) * 1000.0;
                rest = ms - ms.floor();
                let mut clock = [0; 8];
                note(&mut clock, ms as u32, (1.0f32 / 60.0 * 1000.0) as u32);
                counted += clock[4];
            }
            VirtualFree(page, 0, MEM_RELEASE);
            counted
        }
    }

    #[test]
    fn a_minute_is_counted_as_a_minute() {
        assert_eq!(minute(&super::HAS), 57_600, "the mistake");
        assert!(minute(&super::GETS).abs_diff(60_000) <= 1);
    }

    #[test]
    fn only_the_note_is_another() {
        assert_eq!(super::AT + super::NOTE, 0x222_60F7);
        assert_eq!((&super::HAS[super::NOTE..][..3], &super::GETS[super::NOTE..][..3]), (&[0x89, 0x51, 0x10][..], &[0x89, 0x41, 0x10][..]));
        assert_eq!((0..20).filter(|&i| super::HAS[i] != super::GETS[i]).count(), 1);
    }

    /// The engine's own function, as it is and as it is mended, for ten seconds: it reads its numbers and writes to the clock it is given.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_engines_clock_notes_what_it_goes_on_by() {
        const STEP: usize = 0x0222_6040;
        if !std::arch::is_x86_feature_detected!("avx2") || !std::arch::is_x86_feature_detected!("fma") {
            return;
        }
        let base = super::super::program_tests::lay_out().base;
        // SAFETY: the program of this build, laid out in memory of the test's own; the function calls nothing.
        unsafe {
            // (The clock, the frame's seconds, how fast it goes, and whether the seconds are kept within bounds.)
            let step: extern "system" fn(*mut [u32; 8], f32, f32, u32) = std::mem::transmute(base + STEP);
            // By the clock, and by the sum of its notes.
            let ten_seconds = |fps: u32| {
                let (mut clock, mut noted) = ([0u32; 8], 0);
                for _ in 0..10 * fps {
                    step(&mut clock, 1.0 / fps as f32, 1.0, 0);
                    noted += clock[4];
                }
                (clock[0], noted)
            };
            for (fps, slow) in [(60, 9_600), (144, 8_640), (240, 9_600)] {
                let (clock, noted) = ten_seconds(fps);
                assert!(clock.abs_diff(10_000) <= 1, "{fps}: {clock}");
                assert_eq!(noted, slow, "{fps}: the mistake");
            }
            super::super::mend(base, "LARP_TEST_NOT_SET", super::AT, &super::HAS, &super::GETS, "a test");
            for fps in [60, 144, 240] {
                let (clock, noted) = ten_seconds(fps);
                assert!(clock.abs_diff(10_000) <= 1, "{fps}: {clock}");
                assert_eq!(noted, clock, "{fps}");
            }
            // Nothing goes on while the clock stands.
            let mut clock = [0; 8];
            step(&mut clock, 1.0 / 60.0, 0.0, 0);
            assert_eq!((clock[0], clock[4]), (0, 0));
        }
    }
}
