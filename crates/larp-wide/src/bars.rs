//! The black bars around cutscenes and the idle camera.
//!
//! The title frames them 2:1. On a screen wider than that its sum gives two bars more, at the sides:
//! a fifth of a 32:9 screen each, over a scene that is drawn to the edges. Those go. The ones at the
//! top and bottom stay as they are, across the whole width, and so does F1's choice to have none in the native version.

use crate::{Loader, Put, put};

pub const PART: &str = "cutscenes have no black bars at the sides";

/// Where the title has worked out both sizes, before it multiplies them by how far the bars are in:
/// `vmulps xmm1, xmm1, xmm3`, `vandps xmm0, xmm0, xmm1`. Then `xmm0` begins with the height of those
/// at the top and bottom, and the width of those at the sides.
const SIZES: usize = 0x0191_493a;
const SIZES_CODE: [u8; 8] = [0xc5, 0xf0, 0x59, 0xcb, 0xc5, 0xf8, 0x54, 0xc1];
/// `vinsertps xmm0, xmm0, xmm0, 0x0e` (the first stays, the others are 0); `ret`.
const HEIGHT_ALONE: [u8; 7] = [0xc4, 0xe3, 0x79, 0x21, 0xc0, 0x0e, 0xc3];

fn stub() -> Vec<u8> {
    [&SIZES_CODE[..], &HEIGHT_ALONE].concat()
}

/// # Safety
/// As [`crate::install`].
pub(crate) unsafe fn install(base: usize, loader: &Loader) -> Result<(), String> {
    // SAFETY: by contract; two whole instructions that no branch enters inside, which ours has too.
    unsafe { put(base, loader, vec![Put::Stub(SIZES, &SIZES_CODE, stub())]) }
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(windows)]
    fn the_height_stays_and_the_width_is_none() {
        let at = crate::lasting(&super::stub()).unwrap();
        // All ones: the title's own mask, where a size is above 0.
        let (mask, sizes, half) = ([u32::MAX; 4], [0.111f32, 0.4375, 3.0, 4.0], [0.5f32; 4]);
        let mut left = [9.0f32; 4];
        // SAFETY: the code just made; it changes xmm0 and xmm1 alone.
        unsafe {
            std::arch::asm!("movups xmm0, [{mask}]", "movups xmm1, [{sizes}]", "movups xmm3, [{half}]",
                "call {at}", "movups [{left}], xmm0",
                mask = in(reg) mask.as_ptr(), sizes = in(reg) sizes.as_ptr(), half = in(reg) half.as_ptr(),
                left = in(reg) left.as_mut_ptr(), at = in(reg) at,
                out("xmm0") _, out("xmm1") _, out("xmm3") _);
        }
        assert_eq!(left, [0.0555, 0.0, 0.0, 0.0]);
    }
}
