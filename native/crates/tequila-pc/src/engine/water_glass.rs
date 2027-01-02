//! Glass seen from under water shows what is behind it.
//!
//! With the camera under water the game draws glass a second time after the water, over a small copy of the scene that is to show through it, and then
//! binds its black picture over that copy: windows and windscreens are black. The test that decides it now reads the flag that this pass alone sets, and
//! the copy stays: as many bytes, the same registers, and every other pass as before. `LARP_GLASS_UNDER_WATER=0` leaves the game's test.
//!
//! From Kelvaroq-Resurrectum 0.4.0 (`hooks/water_glass.rs`, d7c04b8, Copyright (C) 2026 the Kelvaroq contributors), after Coroq (InternalEXE/coroq,
//! 9959c35a, Copyright (C) 2026 the Coroq contributors), both GPL-3.0-or-later, by way of Suspect Classic (`apps/suspect/src/water_glass.rs`), on
//! 2026-12-28. Here from Suspect Native (7233a6a6, `native/features.patch`, `engine/water_glass.rs`), whose later form has it off until asked for.
use crate::engine::title_code::{self, Site};

/// `mov eax, esi; or eax, 20h; cmp eax, 2Bh`: pass 0x0B or 0x2B (glass, a mirror).
const TEST: Site = Site { at: 0x20_5046, bytes: &[0x89, 0xF0, 0x83, 0xC8, 0x20, 0x83, 0xF8, 0x2B] };
/// `lea eax, [rsi-0Bh]; and al, 0DFh; or al, dil`: the same, and not drawn again after the water.
const SCENE_BEHIND: [u8; 8] = [0x8D, 0x46, 0xF5, 0x24, 0xDF, 0x40, 0x08, 0xF8];
/// And around it: where the pass (`esi`) and the flag (`edi`) are kept, and the jump behind the test.
const SITES: [&Site; 4] = [
    &TEST,
    &Site { at: 0x20_4CC0, bytes: &[0x89, 0xD6] },
    &Site { at: 0x20_4CD8, bytes: &[0x44, 0x89, 0xCF, 0x44, 0x89, 0xC5] },
    &Site { at: 0x20_504E, bytes: &[0x0F, 0x84, 0xEA, 0x02, 0x00, 0x00, 0x89, 0xE9, 0x89, 0xFA, 0x41, 0x89, 0xD8] },
];

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract; both tests are whole instructions of the same length that change only `eax` and the flags.
    unsafe {
        title_code::compare(base, &SITES)?;
        larp_loader::patch(base + TEST.at, TEST.bytes, &SCENE_BEHIND).map_err(|e| e.to_string())
    }
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    // SAFETY: the mapped program of the build, before any thread of the game runs.
    title_code::guard("LARP_GLASS_UNDER_WATER", "glass seen from under water", "it stays black", || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    /// The test as it stands in the image, with the pass in `esi` and the flag in `edi`: whether the black picture goes behind.
    fn black_behind(image: &Image, pass: u32, after_the_water: bool) -> bool {
        // SAFETY: the function that the test below writes round the bytes.
        let run = unsafe { std::mem::transmute::<usize, extern "system" fn(u32, u32) -> u32>(image.base + TEST.at - 6) };
        // (The flag is a byte: the rest of its register is anything.)
        run(pass, 0xA5A5_A500 | u32::from(after_the_water)) != 0
    }

    #[test]
    fn only_the_glass_drawn_again_after_the_water_keeps_the_scene_behind_it() {
        let image = Image::new(&SITES);
        let wrap = |image: &Image| {
            image.write(TEST.at - 6, &[0x56, 0x57, 0x89, 0xCE, 0x89, 0xD7]); // push rsi; push rdi; mov esi, ecx; mov edi, edx
            image.write(TEST.at + 8, &[0x0F, 0x94, 0xC0, 0x0F, 0xB6, 0xC0, 0x5F, 0x5E, 0xC3]); // sete al; movzx eax, al; pop rdi; pop rsi; ret
        };
        let changed = Image::new(&SITES);
        // SAFETY: the test's own image.
        unsafe { place(changed.base) }.unwrap();
        wrap(&image);
        wrap(&changed);
        // Opaque, over the screen, glass, a mirror.
        for (pass, glass) in [(0x0C, false), (0x0E, false), (0x0B, true), (0x2B, true)] {
            assert_eq!([false, true].map(|after| black_behind(&image, pass, after)), [glass; 2], "{pass:#x}");
            assert_eq!([false, true].map(|after| black_behind(&changed, pass, after)), [glass, false], "{pass:#x}");
        }
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        Image::new(&SITES).refuses_other_code(&SITES, place);
    }
}
