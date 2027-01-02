//! The sun's shadows are worked out for every pixel, everywhere (`LARP_SUN_SHADOW_CHEQUERED=1` leaves it to the title).
//!
//! In some places (beaches, coast roads, motorways) the title works the mask of the sun's shadows out for every second pixel only, like the squares
//! of a chessboard, whatever the quality, and trusts its own temporal anti-aliasing with the rest. That does not run beside DLSS, so the squares stay
//! in the picture. The title also runs other programs there (`be6ce5d849d51127`, `922e1d0ee1e19a85`) in place of `191ecaed66eea3b1`, on which
//! VIPT's sun pass hangs (`render/vipt/places.rs`, `SUN_FIRST`): it was told nothing of the sun in those places.
//!
//! One byte of the numbers the title has picked for a place says so (`mov al, [r14+0Ch]` at `+0x97_EDE9`). `xor eax, eax` and two `nop`s say no,
//! always. The store behind it (`mov [rdi+109h], al`) stays, and is compared before anything changes. Nothing reads RAX or the flags after it.
//!
//! In those places the mask costs as much as it does everywhere else.
//!
//! From Cobalt 1.0.5 (`crates/hustler-pc/src/engine/sun.rs`, GPL-3.0-or-later), which names Peacerabbit (`Peacerabbit/lmb-sun-shadow-fix`) as the one
//! who found the place.

const SWITCH: &str = "LARP_SUN_SHADOW_CHEQUERED";

const ASKS: usize = 0x97_EDE9;
/// `mov al, [r14+0Ch]`, and the store behind it.
const TITLES: [u8; 10] = [0x41, 0x8A, 0x46, 0x0C, 0x88, 0x87, 0x09, 0x01, 0x00, 0x00];
/// `xor eax, eax`, two `nop`s, and the same store.
const OURS: [u8; 10] = [0x31, 0xC0, 0x90, 0x90, 0x88, 0x87, 0x09, 0x01, 0x00, 0x00];

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if larp_core::switch::on(SWITCH) {
        tracing::info!("the engine: the sun's shadows stay every second pixel where the title has them so ({SWITCH}=1)");
        return Ok(());
    }
    // SAFETY: by contract; all ten bytes are compared, and the instructions keep their length.
    unsafe { super::change(base, ASKS, &TITLES, &OURS, "the sun's shadows for every pixel") }?;
    tracing::info!("the engine: the sun's shadows are worked out for every pixel everywhere ({SWITCH})");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn only_the_word_for_it_brings_the_squares_back() {
        let chequered = |value: Option<&str>| larp_core::switch::value_on(SWITCH, value.map(OsStr::new));
        assert_eq!([None, Some(""), Some("0"), Some("off"), Some(" No ")].map(chequered), [false; 5]);
        assert_eq!([Some("1"), Some(" On "), Some("true"), Some("yes")].map(chequered), [true; 4]);
    }

    /// Both, run with a one where the title says "every second pixel": what the store behind them writes.
    #[test]
    fn the_title_passes_the_byte_on_and_ours_says_no() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

        assert_eq!(TITLES[4..], OURS[4..]);
        // SAFETY: a page of our own, freed below.
        let page = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
        assert!(!page.is_null());
        for (code, want) in [(TITLES, 1u8), (OURS, 0)] {
            let mut picked = [0u8; 0x10];
            picked[0xC] = 1;
            let mut view = [0xAAu8; 0x110];
            // SAFETY: the ten bytes and a `ret`; R14 and RDI point to what they read and write.
            unsafe {
                std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast::<u8>(), code.len());
                page.cast::<u8>().add(code.len()).write(0xC3);
                std::arch::asm!("call {page}", page = in(reg) page, in("r14") picked.as_ptr(), in("rdi") view.as_mut_ptr(), out("rax") _);
            }
            assert_eq!(view[0x109], want);
            view[0x109] = 0xAA;
            assert_eq!(view, [0xAA; 0x110], "nothing beside it");
        }
        // SAFETY: as above.
        unsafe { VirtualFree(page, 0, MEM_RELEASE) };
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_program_has_the_byte_where_it_is_looked_for() {
        let laid = crate::engine::program_tests::lay_out();
        let before = laid.code().to_vec();
        // SAFETY: the program of this build, of which nothing ever runs.
        unsafe { crate::engine::change(laid.base, ASKS, &TITLES, &OURS, "the sun") }.unwrap();
        laid.assert_changed_only_in(&before, ASKS..ASKS + 4);
    }
}
