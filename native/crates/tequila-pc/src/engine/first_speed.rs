//! The speed the title stores for a thing that had no place the frame before.
//!
//! When the title takes a thing's state over into what it draws (title+0x8_EEE0) it stores how far that moved: the thing's place less the one what
//! is drawn still has, packed into 32 bits at +0xF4 of it. Every entry of the rays' scene carries that word, and the traced passes read it as the
//! speed of what a ray hit; the sun's shadows give up their smoothing over time where the caster moves. What was just made, as when a thing goes over
//! to its next level of detail, has no place yet, so its first "speed" is its whole place on the map, thousands of metres in one frame. A thing that
//! stands still is not taken over again, so the word stays: the shadow of a fence was dots for as long as the camera moved.
//!
//! This stores 0 for what had no place at all, and for a move of 64 m or more in one frame, faster than anything the title moves. Any other speed is
//! stored as it was. `LARP_FIRST_SPEED=0` leaves the title alone.
//!
//! From manupa14's pull request 578 of larp-more-better (e99775e), by way of Suspect Classic's `first_speed.rs` (github.com/DKSus17/Suspect, 7233a6a)
//! and Mandy's `first_move.rs` (6bbf821), which found that a place has a fourth word, its cell; all GPL-3.0-or-later.
use crate::engine::title_code::{self, Site};

const SWITCH: &str = "LARP_FIRST_SPEED";

/// `mov [rdi+0xF4], eax`: the packed move (eax) goes into what is drawn (rdi). `rsi` points at its old matrix (a copy on the stack), whose place is at
/// +0x30: whole metres in three floats, and the cell behind them.
///
/// What stands in for it changes `eax`, `ecx` and the flags. The title needs none of them behind it: it jumps to title+0x8_FBE5, sets `rcx` there,
/// calls title+0x4E3_EFF0, takes `rax` from it, and the next flags it reads are those of the `cmp` at title+0x8_FC1B.
const STORE: Site = Site { at: 0x8_FBD8, bytes: &[0x89, 0x87, 0xF4, 0x00, 0x00, 0x00] };

/// The word is three signed parts of nine bits and their shared exponent in the top five; from the exponent 22 on the largest part is 64 m or more.
/// (No longer than the 48 bytes `call_stub` has room for.)
///
/// ```text
/// mov ecx, [rsi+0x30]; or ecx, [rsi+0x34]; or ecx, [rsi+0x38]; or ecx, [rsi+0x3C]; jz none
/// cmp eax, 22 << 27; jb keep
/// none: xor eax, eax
/// keep: mov [rdi+0xF4], eax; ret
/// ```
const STUB: [u8; 30] = [
    0x8B, 0x4E, 0x30, 0x0B, 0x4E, 0x34, 0x0B, 0x4E, 0x38, 0x0B, 0x4E, 0x3C, 0x74, 0x07, 0x3D, 0x00, 0x00, 0x00, 0xB0, 0x72, 0x02, 0x31, 0xC0, 0x89, 0x87,
    0xF4, 0x00, 0x00, 0x00, 0xC3,
];

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract. One whole instruction, which no branch enters but at its start; the stub needs only what the instruction did.
    unsafe {
        title_code::compare(base, &[&STORE])?;
        larp_loader::call_stub(base + STORE.at, STORE.bytes, &STUB)
    }
    .map_err(|e| e.to_string())
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    // SAFETY: the mapped program of the build, before any thread of the game runs.
    title_code::guard(SWITCH, "the first speed of new things", "the sun's shadow of what has just appeared can be dots", || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    /// The title's packing (title+0x8_FB01..0x8_FBD5): the parts to the nearest step of the largest's exponent, signs in bits 0, 9 and 18, eight bits
    /// above each, the shared exponent on top.
    fn pack(v: [f32; 3]) -> u32 {
        let most = v.iter().fold(0f32, |m, c| m.max(c.abs()));
        let exponent = if most == 0.0 { 0 } else { (most.log2().floor() as i32 + 16).clamp(0, 31) };
        v.iter().enumerate().fold((exponent as u32) << 27, |w, (i, c)| {
            let part = ((c.abs() / 2f32.powi(exponent - 24)) as u32) & 0x1fe;
            w | (part | u32::from(*c < 0.0)) << (9 * i)
        })
    }

    /// The title's place with the change in it, and a return behind.
    fn changed() -> Image {
        let image = Image::new(&[&STORE]);
        image.write(STORE.at + STORE.bytes.len(), &[0xC3]);
        // SAFETY: the test's own image, which nothing runs yet.
        unsafe { place(image.base) }.unwrap();
        image
    }

    /// What is stored for a thing that was at `old`, in `cell`.
    fn stored(image: &Image, old: [f32; 3], cell: u32, word: u32) -> u32 {
        let mut matrix = [1f32; 16];
        matrix[12..15].copy_from_slice(&old);
        matrix[15] = f32::from_bits(cell);
        let mut drawn = [0xffff_ffffu32; 0x100 / 4];
        // SAFETY: the code reads the matrix, writes the one word, and changes eax, ecx and the flags.
        unsafe {
            std::arch::asm!(
                "call {code}",
                code = in(reg) image.base + STORE.at,
                inout("eax") word => _,
                out("ecx") _,
                in("rsi") matrix.as_ptr(),
                in("rdi") drawn.as_mut_ptr(),
            );
        }
        assert!(drawn.iter().enumerate().all(|(i, w)| i == 0xF4 / 4 || *w == 0xffff_ffff), "a word beside the speed was written");
        drawn[0xF4 / 4]
    }

    #[test]
    fn a_first_place_is_no_move_and_real_moves_stay() {
        let image = changed();
        let stored = |old, cell, word| stored(&image, old, cell, word);
        // A fence, as read from the title's table: its place, not a speed.
        assert_eq!(stored([0.0; 3], 0, 0xe011_b54f), 0);
        assert_eq!(stored([-5332.0, 3505.0, 66.0], 0, 0xe011_b54f), 0);
        // Near the middle of the map the place is small: that there was none before tells.
        assert_eq!(stored([0.0; 3], 0, pack([12.0, -30.0, 5.0])), 0);
        // At the very corner of a cell there was one.
        assert_eq!(stored([0.0; 3], 0x1234, pack([1.5, 0.2, -0.01])), pack([1.5, 0.2, -0.01]));
        // A walk, a car, a jet at 30 frames a second.
        for v in [[0.0244f32, -0.05, 0.0], [1.5, 0.2, -0.01], [-10.0, 12.0, 3.0], [0.0, 63.0, 0.0]] {
            assert_ne!(pack(v), 0, "{v:?}");
            for old in [[-5332.0, 3505.0, 66.0], [0.0, 3505.0, 0.0], [0.0, 0.0, -7.0]] {
                assert_eq!(stored(old, 0, pack(v)), pack(v), "{v:?} from {old:?}");
            }
        }
        assert_eq!(stored([0.0, 0.0, -7.0], 0, 0), 0);
        assert_eq!(stored([5.0; 3], 0x1234, pack([0.0, 64.0, 0.0])), 0);
    }

    #[test]
    fn the_stand_in_ends_with_the_store_and_a_return_and_there_is_room_for_it() {
        assert_eq!(STUB[23..29], *STORE.bytes);
        assert_eq!(STUB.last(), Some(&0xC3));
        assert!(STUB.len() <= 48);
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        Image::new(&[&STORE]).refuses_other_code(&[&STORE], place);
    }
}
