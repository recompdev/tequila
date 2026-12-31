//! Two flags of a sound's settings, read with an instruction every processor has.
//!
//! Two functions of the title (+0x43D4290 and +0x43D47A0) work out levels and filters for each entry of a sound's two lists. Both take two
//! flags from one byte, and to have it twice they copy it beside itself with `insertq`. That is SSE4a, which only AMD's processors have. On any
//! other one it is an exception, and the loader (`console_insn/insertq_thunk.rs`) makes such an instruction a call where it first faults, in one
//! exchange of the sixteen bytes around it. These two lie across two such blocks, the only ones of the program's that do, so they stayed as they
//! were and faulted for every entry, each time.
//!
//! An unpack of the low bytes stands in their place now, as long as the old instruction and put in before the game runs: no call, no stub and
//! nothing of ours while it runs. It leaves other bytes than `insertq` above the second one. The mask right behind it drops those, and the load
//! behind the mask writes the whole register anew. `LARP_SOUND_FLAGS=0` leaves the title's instructions, and the exceptions.
//!
//! The two places, the new instruction and the way they are tested are EngineHook's (`crates/enginehook-adapter/src/sound_flags` and
//! `sites/sound-flags.toml`, dfd0ad8, GPL-3.0-or-later).
use crate::engine::title_code::{self, Site};

const SWITCH: &str = "LARP_SOUND_FLAGS";

/// `insertq xmm0, xmm0, 8, 8`: byte 1 becomes byte 0.
const TITLE: [u8; 6] = [0xF2, 0x0F, 0x78, 0xC0, 0x08, 0x08];
/// `vpunpcklbw xmm0, xmm0, xmm0` and a no-op of two bytes: every low byte twice, so byte 1 becomes byte 0.
const PLAIN: [u8; 6] = [0xC5, 0xF9, 0x60, 0xC0, 0x66, 0x90];

/// In the function at +0x43D4290.
const FIRST: Site = Site {
    at: 0x43D_440E,
    bytes: &[
        0xF2, 0x0F, 0x78, 0xC0, 0x08, 0x08, // insertq xmm0, xmm0, 8, 8
        0xC5, 0xF9, 0xDB, 0x0D, 0xD4, 0x90, 0xDA, 0x01, // vpand xmm1, xmm0, [the mask]
        0xC5, 0xF9, 0x6E, 0x47, 0x0A, // vmovd xmm0, [rdi+0Ah]
    ],
};
/// In the function at +0x43D47A0.
const SECOND: Site = Site {
    at: 0x43D_491B,
    bytes: &[
        0xF2, 0x0F, 0x78, 0xC0, 0x08, 0x08, // insertq xmm0, xmm0, 8, 8
        0xC5, 0xF9, 0xDB, 0x0D, 0xC7, 0x8B, 0xDA, 0x01, // vpand xmm1, xmm0, [the mask]
        0xC5, 0xF9, 0x6E, 0x47, 0x07, // vmovd xmm0, [rdi+7]
    ],
};
/// What both keep: one bit of byte 0, one of byte 1 and nothing above.
const MASK: Site = Site { at: 0x617_D4F0, bytes: &[2, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0] };
const SITES: [&Site; 3] = [&FIRST, &SECOND, &MASK];

/// Compares both places and the mask, and then changes the two instructions.
///
/// # Safety
/// `base` is a mapped image that reaches past all of them, and no title code runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by the contract.
    unsafe { title_code::compare(base, &SITES) }?;
    for site in [&FIRST, &SECOND] {
        // SAFETY: a whole instruction, compared above, and as many bytes for it. Each works without the other.
        unsafe { larp_loader::patch(base + site.at, &TITLE, &PLAIN) }.map_err(|e| format!("title+{:#x}: {e}", site.at))?;
    }
    Ok(())
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        SWITCH,
        "two flags of a sound",
        "without SSE4a each look at them is an exception",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    const RET: [u8; 1] = [0xC3];
    /// Each place, and where its last instruction reads.
    const PLACES: [(&Site, usize); 2] = [(&FIRST, 0x0A), (&SECOND, 0x07)];
    /// The title gives the flags' byte with whatever else its register holds.
    const ABOVE: [u32; 4] = [0, 0xFFFF_FF00, 0x0402_0400, 0x5A5A_A500];

    /// The program's three pieces, with a way back behind each of the two places.
    fn image() -> Image {
        let image = Image::new(&SITES);
        for (site, _) in PLACES {
            image.write(site.at + site.bytes.len(), &RET);
        }
        image
    }

    fn code(image: &Image) -> [Vec<u8>; 3] {
        SITES.map(|site| image.read(site.at, site.bytes.len()))
    }

    /// Runs the three instructions at `code` as the title does, `flags` in ebp and `entry` in rdi, and gives xmm1 and xmm0 after them.
    #[inline(never)]
    fn run(code: usize, flags: u32, entry: &[u8; 16]) -> [[u8; 16]; 2] {
        let mut after = [[0u8; 16]; 2];
        // SAFETY: a leaf that ends in `ret`; it changes the two registers named here and reads 14 bytes of `entry` at the most.
        unsafe {
            std::arch::asm!(
                "vmovd xmm0, {flags:e}",
                "call {code}",
                "vmovdqu [{after}], xmm1",
                "vmovdqu [{after} + 16], xmm0",
                flags = in(reg) flags, code = in(reg) code, after = in(reg) after.as_mut_ptr(),
                in("rdi") entry.as_ptr(), out("xmm0") _, out("xmm1") _,
            );
        }
        after
    }

    /// Every value of the flags' byte at both places of the program at `base`: the two flags, each in its byte, and the load behind them.
    fn gives_the_two_flags(base: usize, whose: &str) {
        for (site, offset) in PLACES {
            for flags in ABOVE.into_iter().flat_map(|above| (0..=0xFF).map(move |low| above | low)) {
                let loaded = (0x1234_5678 ^ flags).to_le_bytes();
                let mut entry = [0xEE; 16];
                entry[offset..offset + 4].copy_from_slice(&loaded);
                let mut wanted = [[0; 16]; 2];
                wanted[0][0] = flags as u8 & 2;
                wanted[0][1] = flags as u8 & 4;
                wanted[1][..4].copy_from_slice(&loaded);
                assert_eq!(run(base + site.at, flags, &entry), wanted, "{whose}: +{:#x}, {flags:#x}", site.at);
            }
        }
    }

    #[test]
    fn the_new_instruction_gives_the_title_the_same_two_flags() {
        let ours = image();
        // SAFETY: the test's own memory, in which nothing runs yet.
        unsafe { place(ours.base) }.unwrap();
        gives_the_two_flags(ours.base, "ours");
        // (Anywhere else the title's own is an exception: the comparison below.)
        if std::arch::is_x86_feature_detected!("sse4a") {
            gives_the_two_flags(image().base, "the title's");
        }
    }

    #[test]
    fn only_the_two_instructions_change_and_the_switch_leaves_them() {
        let image = image();
        let mut wanted = code(&image);
        install(image.base);
        if crate::engine::enabled(SWITCH) {
            wanted[..2].iter_mut().for_each(|site| site[..PLAIN.len()].copy_from_slice(&PLAIN));
        }
        assert_eq!(code(&image), wanted);
        for (site, _) in PLACES {
            assert_eq!(image.read(site.at + site.bytes.len(), 1), RET);
        }
    }

    #[test]
    fn other_code_or_another_mask_is_left_alone() {
        image().refuses_other_code(&SITES, place);
    }

    /// Why the loader cannot change them where they fault: no exchange of 16 bytes holds a whole one.
    #[test]
    fn both_lie_across_two_blocks_and_read_the_one_mask() {
        for (site, offset) in PLACES {
            assert!(site.at % 16 + TITLE.len() > 16, "+{:#x}", site.at);
            assert_eq!(site.bytes[..6], TITLE);
            assert_eq!(site.bytes[6..10], [0xC5, 0xF9, 0xDB, 0x0D]);
            let to_mask = i32::from_le_bytes(site.bytes[10..14].try_into().unwrap());
            assert_eq!((site.at + 14).wrapping_add_signed(to_mask as isize), MASK.at);
            assert_eq!(site.bytes[14..], [0xC5, 0xF9, 0x6E, 0x47, offset as u8]);
        }
        assert!(MASK.bytes[2..].iter().all(|&b| b == 0), "what differs above the second byte is dropped");
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_has_both_and_nothing_else_of_the_two_functions_changes() {
        const FUNCTIONS: std::ops::Range<usize> = 0x43D_4290..0x43D_4C36;
        let laid = crate::engine::program_tests::lay_out();
        // SAFETY: inside the test's own copy of the program, which nothing runs.
        let functions = || unsafe { std::slice::from_raw_parts((laid.base + FUNCTIONS.start) as *const u8, FUNCTIONS.len()) }.to_vec();
        let mut wanted = functions();
        install(laid.base);
        if !crate::engine::enabled(SWITCH) {
            assert_eq!(functions(), wanted);
            return;
        }
        for (site, _) in PLACES {
            wanted[site.at - FUNCTIONS.start..][..PLAIN.len()].copy_from_slice(&PLAIN);
        }
        assert_eq!(functions(), wanted);
        for (site, _) in PLACES {
            // SAFETY: as above, and the copy can be written to.
            unsafe { ((laid.base + site.at + site.bytes.len()) as *mut u8).write(RET[0]) };
        }
        gives_the_two_flags(laid.base, "the program's");
    }

    /// The title's own instructions as a processor without SSE4a had them until now, through the loader's handler.
    /// `cargo test --release -p tequila-pc --lib -- --ignored --nocapture --test-threads=1 sound_flags::tests::the_loader`.
    #[test]
    #[ignore = "a comparison with the loader's handler, which stays in the process, and a measurement"]
    fn the_loader_gives_the_same_two_flags_an_exception_each() {
        let (title, ours) = (image(), image());
        // SAFETY: the test's own memory, in which nothing runs yet.
        unsafe { place(ours.base) }.unwrap();
        larp_loader::report_crashes();
        gives_the_two_flags(title.base, "the title's, by the loader");
        gives_the_two_flags(ours.base, "ours");
        assert_eq!(code(&title), SITES.map(|site| site.bytes.to_vec()));
        let entry = [0; 16];
        let each = |image: &Image, site: &Site, times: u32| {
            let start = std::time::Instant::now();
            for n in 0..times {
                std::hint::black_box(run(image.base + site.at, n, &entry));
            }
            start.elapsed().as_secs_f64() * 1e9 / f64::from(times)
        };
        let sse4a = std::arch::is_x86_feature_detected!("sse4a");
        for (site, _) in PLACES {
            for round in 1..=5 {
                let (was, now) = (each(&title, site, 20_000), each(&ours, site, 2_000_000));
                println!("+{:#x}, round {round}: the title's {was:.1} ns, ours {now:.2} ns (SSE4a: {sse4a})", site.at);
            }
        }
    }
}
