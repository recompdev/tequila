// SPDX-License-Identifier: GPL-3.0-or-later
//! Upscaler = Off keeps the title's temporal AA and its camera jitter at 1:1.
//! After EngineHook's output_size/technique_scales (GPL-3.0-or-later).
//!
//! Technique 6 sets two factors before the size queries at boot and on reset.
//! +0x7e9440 clamps the scene factor to [0.2, 1], +0x7e9380 uses the output
//! factor directly. Both multiply the display dimensions and truncate. On
//! Series X even the latter can be 2/3, leaving a final enlargement to present.
//! Set both before target and viewport creation. Leave the UI plane, explicit
//! supersampling, window fit and temporal sample sequence alone.
use std::sync::OnceLock;
use std::sync::atomic::AtomicUsize;

const SWITCH: &str = "LARP_PC_TRUE_NATIVE_OFF";
const ONE: u32 = 1.0f32.to_bits();
const SCENE: usize = 0x90;
const OUTPUT: usize = 0x94;

// Vtable slot +0x48. Check the whole setter, including the call to +0x1fb4300,
// vmaxss with the scene factor, and the store of the result to the output factor.
const SETTER: usize = 0x28F_1E70;
const CODE: [u8; 45] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0xC7, 0x81, 0x90, 0, 0, 0, 0xAB, 0xAA, 0x2A,
    0x3F, 0xE8, 0x79, 0x24, 0x6C, 0xFF, 0xC5, 0xFA, 0x5F, 0x86, 0x90, 0, 0, 0, 0xC5, 0xFA, 0x11,
    0x86, 0x94, 0, 0, 0, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3,
];

// Published only after installation succeeds. A refused hook must also leave
// the reset choice, the existing scale hook and texture streaming unchanged.
static ORIGINAL: OnceLock<Setter> = OnceLock::new();

fn selected(which: u32, installed: bool, otherwise: u32) -> u32 {
    if which == 0 && installed {
        ONE
    } else {
        otherwise
    }
}

/// Called only for Who::Own, which also includes automatic and unavailable-provider fallbacks.
pub(super) fn part(which: u32) -> u32 {
    selected(which, ORIGINAL.get().is_some(), crate::scale::wished())
}

type Setter = extern "system" fn(*mut u8);

/// # Safety
/// A non-null object is the title's writable temporal technique, original its displaced setter.
unsafe fn apply(object: *mut u8, part: u32, original: Setter) {
    if object.is_null() {
        return;
    }
    if part != ONE {
        original(object);
        return;
    }
    // SAFETY: the two fields written by CODE, on the thread sizing this technique.
    unsafe {
        object.add(SCENE).cast::<u32>().write_unaligned(ONE);
        object.add(OUTPUT).cast::<u32>().write_unaligned(ONE);
    }
}

extern "system" fn scales(object: *mut u8) {
    let Some(&original) = ORIGINAL.get() else {
        return;
    };
    // Use the choice latched by the reset. Reading the menu here could mix
    // scales between two queries for the same set of targets.
    let part = super::upscaler::own_part();
    // SAFETY: install publishes the trampoline before the title starts. This
    // is the verified setter's sole argument and its original signature.
    unsafe { apply(object, part, original) };
}

fn matches_setter(code: &[u8], scale: u32) -> bool {
    // scale::install runs first and may already have patched the immediate
    // at +0x28f1e78. Accept exactly the value it chose, with no wildcard.
    let mut expected = CODE;
    expected[14..18].copy_from_slice(&scale.to_le_bytes());
    code == expected
}

fn fits(w: u32, h: u32) -> bool {
    // The light list packs each 16-pixel tile coordinate in eight bits.
    w.max(h) <= super::upscaler::LIT_LIMIT as u32
}

/// # Safety
/// The supported image is mapped at base after scale::install, before the title runs.
pub(super) unsafe fn install(base: usize) {
    if !super::dlss_inputs::says(SWITCH) {
        return;
    }
    let scale = crate::scale::wished();
    if let Some((w, h)) = crate::settings::output()
        && !fits(w, h)
    {
        tracing::warn!(
            "upscaler: {w}x{h} exceeds the lighting grid, Off keeps scale {:.3}",
            f32::from_bits(scale)
        );
        return;
    }
    if scale == ONE {
        // Custom resolutions normally already have 1 and max(guard, 1).
        return;
    }
    let at = base + SETTER;
    // SAFETY: the entire setter is in the mapped image.
    match unsafe { place(at, scale) } {
        Ok(original) => {
            let _ = ORIGINAL.set(original);
            tracing::info!(
                "upscaler: Off draws at 1:1 even with LARP_PC_SCALE set ({SWITCH}=0 restores the previous scale)"
            );
        }
        Err(e) => {
            tracing::warn!("upscaler: cannot hook +{SETTER:#x}, Off keeps the existing scale: {e}")
        }
    }
}

/// # Safety
/// The complete function is mapped at `at` and no thread executes it yet.
unsafe fn place(at: usize, scale: u32) -> Result<Setter, String> {
    // SAFETY: the caller guarantees all 45 bytes are readable.
    let code = unsafe { std::slice::from_raw_parts(at as *const u8, CODE.len()) };
    if !matches_setter(code, scale) {
        return Err("unexpected temporal scale setter".into());
    }
    let original = AtomicUsize::new(0);
    // SAFETY: the first eight bytes are three whole, position-independent
    // instructions. The loader compares them again before touching the entry.
    unsafe { larp_loader::detour(at, &CODE[..8], &[], scales as *const () as usize, &original) }
        .map_err(|e| e.to_string())?;
    // SAFETY: a successful detour saved the trampoline for this exact signature.
    Ok(unsafe { std::mem::transmute::<usize, Setter>(original.into_inner()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOCK: u32 = (2.0f32 / 3.0).to_bits();

    #[test]
    fn only_explicit_off_changes_and_only_after_a_successful_install() {
        for prior in [STOCK, 0.5f32.to_bits(), ONE] {
            assert_eq!(selected(0, true, prior), ONE);
            assert_eq!(selected(0, false, prior), prior);
            for which in [1, 2, 3, 4, u32::MAX] {
                assert_eq!(selected(which, true, prior), prior);
            }
        }
        let enabled = super::super::dlss_inputs::unless_off;
        assert!(enabled(None) && enabled(Some("1")));
        assert!(!enabled(Some(" 0 ")));
    }

    #[test]
    fn setter_matches_the_site_table_and_only_the_known_prior_patch() {
        assert_eq!(
            blake3::hash(&CODE).to_hex().as_str(),
            "af5d10acd280ae1dbe0a9458bc36b5b82b8d7de408849e949a279ebd108f6ab4"
        );
        let word = |i: usize| u32::from_le_bytes(CODE[i..i + 4].try_into().unwrap());
        assert_eq!(
            [word(10), word(27), word(35)],
            [SCENE as u32, SCENE as u32, OUTPUT as u32]
        );
        assert_eq!(
            (SETTER + 23).wrapping_add_signed(word(19) as i32 as isize),
            0x1FB_4300
        );
        assert!(matches_setter(&CODE, STOCK));
        assert!(!matches_setter(&CODE[..44], STOCK));
        let mut patched = CODE;
        patched[14..18].copy_from_slice(&0.5f32.to_le_bytes());
        assert!(matches_setter(&patched, 0.5f32.to_bits()));
        assert!(!matches_setter(&patched, STOCK));
        for i in 0..CODE.len() {
            let mut other = CODE;
            other[i] ^= 1;
            let before = other;
            // SAFETY: a complete private copy. A mismatch must refuse before any write.
            assert!(
                unsafe { place(other.as_mut_ptr() as usize, STOCK) }.is_err(),
                "byte {i}"
            );
            assert_eq!(other, before);
        }
    }

    #[test]
    fn checked_detour_preserves_the_displaced_entry_and_the_scale_patch() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };

        // SAFETY: a private page with a copy of the setter. Inspect the entry
        // and trampoline only. No title code runs and ORIGINAL stays untouched.
        unsafe {
            let page = VirtualAlloc(
                std::ptr::null(),
                CODE.len(),
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            );
            assert!(!page.is_null());
            for scale in [STOCK, 0.5f32.to_bits()] {
                let mut expected = CODE;
                expected[14..18].copy_from_slice(&scale.to_le_bytes());
                std::ptr::copy_nonoverlapping(expected.as_ptr(), page.cast(), CODE.len());
                let original = place(page as usize, scale).unwrap();
                let entry = std::slice::from_raw_parts(page.cast::<u8>(), CODE.len());
                assert_eq!(entry[0], 0xe9);
                assert_eq!(&entry[8..], &expected[8..]);
                assert_eq!(
                    std::slice::from_raw_parts(original as *const u8, 8),
                    &CODE[..8]
                );
            }
            assert_ne!(VirtualFree(page, 0, MEM_RELEASE), 0);
        }
    }

    // Stand in for the two console guards. Series S raises only the output.
    extern "system" fn series_x(object: *mut u8) {
        // SAFETY: each test supplies a full scratch object.
        unsafe {
            object.add(SCENE).cast::<u32>().write_unaligned(STOCK);
            object.add(OUTPUT).cast::<u32>().write_unaligned(STOCK);
        }
    }

    extern "system" fn series_s(object: *mut u8) {
        series_x(object);
        // SAFETY: as above.
        unsafe { object.add(OUTPUT).cast::<u32>().write_unaligned(ONE) };
    }

    #[test]
    fn reset_switches_both_fields_together_and_preserves_the_rest() {
        for (setter, output) in [(series_x as Setter, STOCK), (series_s as Setter, ONE)] {
            let mut object = [0xa5; 0xa0];
            for (part, expected) in [
                (STOCK, [STOCK, output]),
                (ONE, [ONE; 2]),
                (STOCK, [STOCK, output]),
            ] {
                // SAFETY: writable through both fields, with sentinel bytes on either side.
                unsafe { apply(object.as_mut_ptr(), part, setter) };
                let mut want = [0xa5; 0xa0];
                want[SCENE..OUTPUT].copy_from_slice(&expected[0].to_le_bytes());
                want[OUTPUT..OUTPUT + 4].copy_from_slice(&expected[1].to_le_bytes());
                assert_eq!(object, want);
            }
        }
    }

    #[test]
    fn scene_and_resolve_keep_each_display_pixel_with_no_tile_rounding() {
        let mut object = [0; 0xa0];
        // SAFETY: scratch technique as above.
        unsafe { apply(object.as_mut_ptr(), ONE, series_x) };
        let [scene, output] =
            [SCENE, OUTPUT].map(|i| f32::from_le_bytes(object[i..i + 4].try_into().unwrap()));
        let sizes = larp_game::settings::TITLE_SIZES.into_iter().chain([
            (3440, 1440),
            (3840, 1600),
            (2560, 1600),
            (2561, 1441),
            (4096, 2160),
        ]);
        for (w, h) in sizes {
            assert!(fits(w, h));
            for scale in [scene.clamp(0.2, 1.0), output] {
                let size = [w, h].map(|n| (n as f32 * scale) as u32);
                assert_eq!(size, [w, h]);
                let canvas = super::super::canvas::Canvas::of(size, Some([w, h]));
                assert_eq!(
                    (canvas.picture, canvas.size, canvas.at),
                    (size, size, [0, 0])
                );
            }
        }
        assert!(!fits(4097, 2160) && !fits(5120, 1440) && !fits(3840, 4320));
    }
}
