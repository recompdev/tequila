//! The block of memory the engine cuts its back buffers from.
//!
//! It asks for one block, as large as a number it has for each kind of console says, cuts every back buffer out of it, and stops the program unless
//! less than 2 MiB are left. So the number must fit the output of this run: two pictures of that size, and two for the interface, which has a plane
//! of its own of 3840x2160 (if the output has that size itself: only with [`apart`]).
use std::sync::OnceLock;

/// The interface's plane, as the settings have it (`crate::settings`), unless it is laid out for a picture of another shape ([`super::wide`]).
const INTERFACE: (u32, u32) = (3840, 2160);
/// A picture is kept in squares of so many pixels a side, 64 KiB each.
const SQUARE: u32 = 128;
const SQUARE_BYTES: u64 = 64 << 10;
/// What is left must be less than this.
const STEP: u64 = 2 << 20;

fn bytes(width: u32, height: u32, apart: bool, plane: (u32, u32)) -> Option<u32> {
    if width == 0 || height == 0 {
        return None;
    }
    let picture = |(w, h): (u32, u32)| u64::from(w.div_ceil(SQUARE)) * u64::from(h.div_ceil(SQUARE)) * SQUARE_BYTES;
    let interface = if (width, height) == INTERFACE && !apart { 0 } else { picture(plane) };
    u32::try_from((2 * (picture((width, height)) + interface)).next_multiple_of(STEP)).ok()
}

/// The size the block was made for.
static FITS: OnceLock<(u32, u32)> = OnceLock::new();

/// Whether the interface has a plane of its own at an output of 3840x2160 too, for which the engine by itself draws it into the picture: generated
/// pictures and Frame Warp would move it with the scene. `LARP_UI_PLANE_4K=0`: it has none. (Tequila's switch, which is off by itself there: that
/// renderer copies the picture before the interface comes into it instead.)
pub(crate) fn apart() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_UI_PLANE_4K").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// Whether there is room for that plane: the engine stops at a block that is not of the size its back buffers need.
pub(crate) fn has_room_apart() -> bool {
    apart() && FITS.get() == Some(&INTERFACE)
}

/// Makes the block fit an output of this size.
///
/// # Safety
/// The program of this build is mapped at `base` and has not made its back buffers yet. (That happens once, after its first settings.)
pub unsafe fn fit(base: usize, width: u32, height: u32) -> Result<(), String> {
    if FITS.get() == Some(&(width, height)) {
        return Ok(());
    }
    let sites = super::known(super::places()?.capacities.as_ref(), "the back buffers' block")?.backbuffer_budget;
    let bytes = bytes(width, height, apart(), super::wide::plane().unwrap_or(INTERFACE)).ok_or_else(|| format!("no back buffers for an output of {width}x{height}"))?;
    for (rva, opcode, stock) in sites {
        let code = |n: u32| {
            let mut code = [opcode; 5];
            code[1..].copy_from_slice(&n.to_le_bytes());
            code
        };
        // SAFETY: by contract: only making the back buffers runs this code.
        unsafe { super::change(base, rva, &code(stock), &code(bytes), "the back buffers' block") }?;
    }
    let _ = FITS.set((width, height));
    tracing::info!("the engine: {} MiB for the back buffers of an output of {width}x{height}", bytes >> 20);
    Ok(())
}

#[cfg(test)]
mod tests {
    fn bytes(w: u32, h: u32) -> Option<u32> {
        super::bytes(w, h, false, super::INTERFACE)
    }

    #[test]
    fn the_block_fits_each_output() {
        // The engine's own two numbers: two pictures of 3840x2160 on one console, two of 1920x1080 and the interface's on the other.
        assert_eq!((bytes(3840, 2160), bytes(1920, 1080)), (Some(0x0400_0000), Some(0x0520_0000)));
        assert_eq!([(2560, 1440), (1664, 936), (1280, 720)].map(|(w, h)| bytes(w, h)), [Some(0x05E0_0000), Some(0x04E0_0000), Some(0x0480_0000)]);
        // Outputs of another shape: as large as in Darner, where they run.
        assert_eq!([(3440, 1440), (5120, 1440)].map(|(w, h)| bytes(w, h)), [Some(106 << 20), Some(124 << 20)]);
        // 3840x2160 with the interface's beside it: four of that size.
        assert_eq!(super::bytes(3840, 2160, true, super::INTERFACE), Some(0x0800_0000));
        // An interface of the output's shape: as large as in LarpSandwich Native, where it runs.
        let wide = |w, h| super::bytes(w, h, true, larp_game::settings::ui_plane(w, h));
        assert_eq!([(2560, 1600), (1920, 1200), (3840, 2400)].map(|(w, h)| wide(w, h)), [Some(0x0680_0000), Some(0x05A0_0000), Some(0x0920_0000)]);
        assert_eq!(super::bytes(2560, 1440, true, super::INTERFACE), bytes(2560, 1440));
        // Past 3840x2160 in both directions it is laid out smaller, but drawn as large as the picture: four of that size.
        assert_eq!(super::bytes(6016, 3384, true, (6016, 3384)), Some((4 * 47 * 27 * (64 << 10) as u32).next_multiple_of(2 << 20)));
        assert_eq!((bytes(0, 1440), bytes(2560, 0)), (None, None));
    }
}
