//! Indirect light is kept in a cache of levels around the camera: three of them at the lowest setting, five at the
//! others. The title makes its memory anew at a reset, sizes it by two numbers of levels, and only writes the
//! setting's number there when all is made. So after a change from the lowest setting there is room for three while
//! the frames use five: what goes to the far two is lost and nothing is read from them, until another reset.
//!
//! Now both numbers are the setting's before the memory is made, from the same row of the title's table.
//!
//! The reset then asks for the new cache to be emptied, in a byte that the next frame works out anew without reading
//! it. That frame does empty the cache when the byte behind it says that a loading picture stood there in the frame
//! before, so the request goes there. `LARP_FIX_LIGHT_CACHE=0` turns both off.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use super::edits::{Edit, How, apply, branches, keep, names};
use crate::engine::title_code::Site;
use crate::title::get;

/// The reset's last steps: `sub rsp, 0x28; call settings; mov ecx, [rax+0x58]; call make`.
const RESET: Site = Site {
    at: 0x570_97C0,
    bytes: &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0xE7, 0x29, 0x94, 0xFF, 0x8B, 0x48, 0x58, 0xE8, 0x6F, 0xA3, 0x5C, 0xFB],
};
/// `mov byte [empty it], 1`, and the same for the byte behind.
const ASK: Site = Site { at: 0x570_97D1, bytes: &[0xC6, 0x05, 0x00, 0x47, 0x44, 0x01, 0x01] };
const ASK_BEHIND: [u8; 7] = [0xC6, 0x05, 0x01, 0x47, 0x44, 0x01, 0x01];
/// The frame: `cmp [loading before], bl`, and `mov [empty it], dil` made of that and of `bl`.
const FRAME: Site = Site {
    at: 0x22_CCDE,
    bytes: &[
        0x38, 0x1D, 0xF5, 0x11, 0x92, 0x06, 0x89, 0xDF, 0x0F, 0x95, 0xC0, 0x40, 0x80, 0xF7, 0x01, 0x40, 0x20, 0xC7,
        0x89, 0xF8, 0x40, 0x88, 0x3D, 0xDF, 0x11, 0x92, 0x06,
    ],
};
/// In `make`: `call row`, `mov eax, [rax+0xf8]`, and the two stores at its end.
const ROW: Site = Site { at: 0xCD_3B69, bytes: &[0xE8, 0xA2, 0xE2, 0x77, 0x04] };
const LEVELS: Site = Site { at: 0xCD_3B7E, bytes: &[0x8B, 0x80, 0xF8, 0, 0, 0] };
const STORES: Site =
    Site { at: 0xCD_7241, bytes: &[0x89, 0x15, 0x31, 0x6B, 0xE7, 0x05, 0x89, 0x15, 0xB7, 0x6B, 0xE7, 0x05] };

const MAKE: usize = branches(&RESET);
const ROW_OF: usize = branches(&ROW);
const LEVELS_AT: usize = 0xF8;
/// How many levels the cache's two parts have.
const COUNTS: [usize; 2] = [names(STORES.at, STORES.bytes, 2, 0), names(STORES.at, STORES.bytes, 8, 0)];
const LOADING_BEFORE: usize = names(FRAME.at, FRAME.bytes, 2, 0);
const EMPTY_IT: usize = names(FRAME.at, FRAME.bytes, 23, 0);

static BASE: AtomicUsize = AtomicUsize::new(0);

/// In place of the one call that makes the cache, for a level of the setting.
extern "system" fn make(level: u32) -> u64 {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: two functions and two numbers of the title's, all named by the code compared before, on the thread that
    // makes the cache and would write the numbers next.
    unsafe {
        let row: extern "system" fn(u32) -> usize = std::mem::transmute(base + ROW_OF);
        let levels = get::<u32>(row(level) + LEVELS_AT);
        let before = COUNTS.map(|at| (*((base + at) as *const AtomicU32)).swap(levels, Ordering::AcqRel));
        if before != [levels; 2] {
            tracing::info!(?before, levels, "light cache: made with the levels of its setting");
        }
        let make: extern "system" fn(u32) -> u64 = std::mem::transmute(base + MAKE);
        make(level)
    }
}

pub(super) fn sites() -> Vec<&'static Site> {
    vec![&RESET, &ASK, &FRAME, &ROW, &LEVELS, &STORES]
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    const {
        // The title asks in the byte its frame writes, ours in the one its frame reads.
        assert!(names(ASK.at, ASK.bytes, 2, 1) == EMPTY_IT);
        assert!(names(ASK.at, &ASK_BEHIND, 2, 1) == LOADING_BEFORE);
    }
    BASE.store(base, Ordering::Relaxed);
    let edits = [
        keep(&FRAME),
        keep(&ROW),
        keep(&LEVELS),
        keep(&STORES),
        Edit { site: &RESET, how: How::Call(make as *const () as usize) },
        Edit { site: &ASK, how: How::Bytes(ASK_BEHIND.to_vec()) },
    ];
    // SAFETY: by contract; `make` has the signature of the function called there.
    unsafe { apply(base, &edits) }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    /// Runs the title's reset in the image at `base`, where the functions around it are ours, from `before` levels to
    /// those of `setting`. The levels found when the memory would be made, and the bytes for "empty it" and "loading
    /// before" afterwards.
    ///
    /// # Safety
    /// An image of a test's own with the fix in it and `write` to write there; its function for the rows can run.
    pub unsafe fn reset(base: usize, write: &dyn Fn(usize, &[u8]), before: u32, setting: u32) -> ([u32; 2], [u8; 2]) {
        static FOUND: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
        static SETTINGS: [AtomicU32; 24] = [const { AtomicU32::new(0) }; 24];
        extern "system" fn settings() -> usize {
            SETTINGS.as_ptr() as usize
        }
        extern "system" fn making(_: u32) -> u64 {
            for (found, count) in FOUND.iter().zip(COUNTS) {
                // SAFETY: the test's image.
                found.store(unsafe { get(BASE.load(Ordering::Relaxed) + count) }, Ordering::Relaxed);
            }
            1
        }
        // jmp [rip]
        let go = |to: usize| [&[0xFF, 0x25, 0, 0, 0, 0][..], &to.to_le_bytes()].concat();
        SETTINGS[0x58 / 4].store(setting, Ordering::Relaxed);
        write(names(RESET.at, RESET.bytes, 5, 0), &go(settings as *const () as usize));
        write(MAKE, &go(making as *const () as usize));
        write(EMPTY_IT, &[0, 0]);
        for count in COUNTS {
            write(count, &before.to_le_bytes());
        }
        // SAFETY: by contract.
        unsafe {
            let reset: extern "system" fn() = std::mem::transmute(base + RESET.at);
            reset();
            (FOUND.each_ref().map(|f| f.load(Ordering::Relaxed)), get(base + EMPTY_IT))
        }
    }

    #[test]
    fn the_numbers_are_there_before_the_memory_is_made_and_the_next_frame_empties_it() {
        assert_eq!(LOADING_BEFORE, EMPTY_IT + 1);
        let image = Image::new(&sites());
        // add rsp, 0x28; ret, behind the reset's last store.
        image.write(ASK.at + ASK.bytes.len(), &[0x48, 0x83, 0xC4, 0x28, 0xC3]);
        // mov eax, ecx; shl rax, 8; mov rcx, rows; add rax, rcx; ret
        let mut rows = vec![0u8; 0x400];
        for level in 0..4 {
            rows[0x100 * level + LEVELS_AT] = 30 + level as u8;
        }
        let mut row = vec![0x89, 0xC8, 0x48, 0xC1, 0xE0, 0x08, 0x48, 0xB9];
        row.extend((rows.as_ptr() as usize).to_le_bytes());
        row.extend([0x48, 0x01, 0xC8, 0xC3]);
        image.write(ROW_OF, &row);
        // SAFETY: the test's own image; what it calls is written above and in `reset`.
        unsafe {
            place(image.base).unwrap();
            assert_eq!(reset(image.base, &|at, bytes| image.write(at, bytes), 3, 2), ([32, 32], [0, 1]));
        }
    }
}
