//! Let the engine fade in near geometry and props streamed into view.
//! Adapted from LarpSandwich Native by MochaMishu (GPL-3.0-or-later).
//!
//! +0x2628250 starts newly loaded objects at zero opacity if their level's bit is
//! set. The title clears that mask every frame. Keep intermediate levels 1–4 out
//! of it or the coarse roads and walls can remain over their replacements.

use super::{image, patch_pair};

const NEAR: u8 = 1 << 0;
const PROPS: u8 = 1 << 5;

// mov dword ptr [rip + 0x5fa01b1], 0  (title+0x9df7330)
const MASK: (usize, &[u8], &[u8]) = (
    0x3E5_7175,
    &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, 0, 0, 0, 0],
    &[0xC7, 0x05, 0xB1, 0x01, 0xFA, 0x05, NEAR | PROPS, 0, 0, 0],
);
// add ecx, 51 -> add ecx, 17. The engine still owns the far model and camera cuts.
const STEP: (usize, &[u8], &[u8]) = (0x262_865B, &[0x83, 0xC1, 0x33], &[0x83, 0xC1, 0x11]);

fn wanted(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no" | "engine" | "game" | "stock" | ""
        )
    })
}

/// # Safety
/// The verified game image is idle during startup.
unsafe fn put_in(base: usize) -> Result<(), String> {
    let sites = [STEP, MASK];
    // SAFETY: compare both whole instructions first. A refused second patch restores the first.
    unsafe {
        patch_pair::apply(
            base,
            "15-frame streaming fade (LARP_FADE_IN)",
            sites.map(|(at, old, _)| (at, old)),
            |i, at, old| larp_loader::patch(at, old, sites[i].2).map_err(|e| e.to_string()),
        )
    }
}

/// # Safety
/// As for `engine::install`.
pub(super) unsafe fn install(hash: &str, base: usize) -> Result<(), String> {
    if hash == image::BUILD && wanted(std::env::var("LARP_FADE_IN").ok().as_deref()) {
        // SAFETY: the caller supplies the idle retail image.
        unsafe { put_in(base) }?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "fade_in_tests.rs"]
mod tests;
