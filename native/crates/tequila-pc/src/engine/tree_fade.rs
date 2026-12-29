//! Longer tree imposter-to-3D dither fade (`LARP_TREE_FADE`).
//!
//! In retail build 1.0.2.1, `CS_Tree_BatchCull` crossfades every tree between
//! its flat imposter and 3D mesh over a fixed 5 m band copied from
//! `[r15 + 0x334]` at `0x035a_40d8` (trees only, drawable types `6` and `0x1b`).
//! At driving speed (~20 m/s), 5 m finishes in ~0.25 s (6–7 real frames) and
//! reads like a sudden pop-in even though both sides add up to 1.
//!
//! Replacing that single 9-byte load with a RIP-relative load of the game's own
//! `10.0` (`0x0615_9bd0`, default) or `15.0` (`0x0615_b980`) float constant
//! doubles or triples the smooth dither crossfade without altering `0x0615_a2c4`
//! or the CPU's LOD masks. Set `LARP_TREE_FADE=0` (or `5` / `off`) to keep the
//! stock 5 m fade, or `LARP_TREE_FADE=15` for 15 m.
//!
//! **And the next change behind it**, from the flat imposter to the far model of a whole group of
//! trees: its length is the title's setting `imposter.trees.SLODFadeLength`, read once at the start.
//! The answer is given back [`far_times`] as long (`LARP_TREE_FAR_FADE`: 2 unset, `4`, `0` or `1` for
//! the title's own). The change begins nearer and ends where the title ends it, so nothing is drawn
//! farther away than before. From larp-more-better's pull request 1128 by brunofgmag, whose hook is
//! VODKA's by 0xcreate0 (8cfadee4), both GPL-3.0. That pull request also makes the first change longer,
//! in the programs that sort trees; here the load above has done that already.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// The title build the offsets are of (retail 1.0.2.1).
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// Tree-only fade-length load inside `0x035a_3b80`:
/// `vmovss xmm0, dword ptr [r15 + 0x334]`.
const LOAD: usize = 0x035a_40d8;
const STOCK: [u8; 9] = [0xc4, 0xc1, 0x7a, 0x10, 0x87, 0x34, 0x03, 0x00, 0x00];

/// Retail `f32` constants in `.rdata`: `10.0` and `15.0`.
const TEN: usize = 0x0615_9bd0;
const FIFTEEN: usize = 0x0615_b980;

/// `vmovss xmm0, dword ptr [rip + (TEN - (LOAD + 8))]; nop`
const PATCH_10M: [u8; 9] = [0xc5, 0xfa, 0x10, 0x05, 0xf0, 0x5a, 0xbb, 0x02, 0x90];
/// `vmovss xmm0, dword ptr [rip + (FIFTEEN - (LOAD + 8))]; nop`
const PATCH_15M: [u8; 9] = [0xc5, 0xfa, 0x10, 0x05, 0xa0, 0x78, 0xbb, 0x02, 0x90];

/// The title's getter of a setting by the hash of its name, with what stands where nobody set it.
const GET: usize = 0x0501_aca0;
const GET_HEAD: [u8; 13] = [0x56, 0x48, 0x83, 0xec, 0x30, 0x89, 0xce, 0xc5, 0xfa, 0x11, 0x4c, 0x24, 0x2c];
/// `push rsi; sub rsp, 30h`: what the detour takes of it.
const GET_DISPLACED: usize = 5;
/// `imposter.trees.SLODFadeLength`.
const FAR_FADE_LENGTH: u32 = 0xa810_0a50;

static GET_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// The bits of how many times as long the far change is.
static FAR_TIMES: AtomicU32 = AtomicU32::new(1f32.to_bits());

/// What `LARP_TREE_FAR_FADE` asks for.
fn far_times(raw: Option<&str>) -> f32 {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "1" | "off" | "false" | "no" | "stock") => 1.0,
        Some("4") => 4.0,
        _ => 2.0,
    }
}

/// In the place of the title's getter: every setting as it is but the one.
extern "system" fn get(name: u32, default: f32) -> f32 {
    // SAFETY: the title's own function, set before this one was put in its place.
    let original: extern "system" fn(u32, f32) -> f32 = unsafe { std::mem::transmute(GET_ORIGINAL.load(Ordering::Acquire)) };
    let value = original(name, default);
    if name != FAR_FADE_LENGTH {
        return value;
    }
    let given = value * f32::from_bits(FAR_TIMES.load(Ordering::Relaxed));
    tracing::info!("trees: the change from flat to far trees takes {given} m, not {value} (LARP_TREE_FAR_FADE=0 for the title's own)");
    given
}

/// Makes the change from flat to far trees longer.
///
/// # Safety
/// As [`install`].
unsafe fn install_far(base: usize) {
    let times = far_times(std::env::var("LARP_TREE_FAR_FADE").ok().as_deref());
    if times == 1.0 {
        tracing::info!("trees: the change from flat to far trees is the title's own (LARP_TREE_FAR_FADE)");
        return;
    }
    // SAFETY: the caller's: a mapped image that reaches past it.
    if unsafe { !matches(base + GET, &GET_HEAD) } {
        tracing::warn!("trees: the title's getter of settings is not where it should be; the change from flat to far trees stays as it is");
        return;
    }
    FAR_TIMES.store(times.to_bits(), Ordering::Relaxed);
    // SAFETY: whole instructions of a function that nothing runs yet, compared above; ours takes the same.
    if let Err(why) = unsafe { larp_loader::detour(base + GET, &GET_HEAD[..GET_DISPLACED], &[], get as *const () as usize, &GET_ORIGINAL) } {
        tracing::warn!("trees: the change from flat to far trees stays as it is: {why}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fade {
    Ten,
    Fifteen,
}

impl Fade {
    const fn meters(self) -> f32 {
        match self {
            Fade::Ten => 10.0,
            Fade::Fifteen => 15.0,
        }
    }

    const fn constant_rva(self) -> usize {
        match self {
            Fade::Ten => TEN,
            Fade::Fifteen => FIFTEEN,
        }
    }

    const fn bytes(self) -> &'static [u8; 9] {
        match self {
            Fade::Ten => &PATCH_10M,
            Fade::Fifteen => &PATCH_15M,
        }
    }
}

fn choice(raw: Option<&str>) -> Option<Fade> {
    let Some(raw) = raw else {
        return Some(Fade::Ten);
    };
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "" | "1" | "on" | "true" | "yes" | "10" | "10m" => Some(Fade::Ten),
        "15" | "15m" => Some(Fade::Fifteen),
        "0" | "5" | "5m" | "off" | "false" | "no" | "stock" => None,
        _ => {
            tracing::warn!("trees: ignoring unknown LARP_TREE_FADE={raw:?}; using 10 m");
            Some(Fade::Ten)
        }
    }
}

fn supported(hash: &str) -> bool {
    hash.eq_ignore_ascii_case(BUILD)
}

unsafe fn matches(at: usize, expected: &[u8]) -> bool {
    unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) == expected }
}

/// Lengthens the tree imposter-to-3D crossfade band from 5 m to 10 m (or 15 m)
/// unless `LARP_TREE_FADE=0` / `5` / `off`.
///
/// # Safety
/// `base` must be the mapped image of the build `hash`, with no title code
/// running yet.
pub(super) unsafe fn install(hash: &str, base: usize) -> bool {
    if supported(hash) {
        // SAFETY: the caller's.
        unsafe { install_far(base) };
    }
    let Some(fade) = choice(std::env::var("LARP_TREE_FADE").ok().as_deref()) else {
        tracing::info!("trees: imposter fade kept at stock 5 m (LARP_TREE_FADE)");
        return false;
    };
    if !supported(hash) {
        tracing::warn!("trees: not this title build, imposter fade stays 5 m");
        return false;
    }
    // SAFETY: the caller's.
    let on = unsafe { install_at(base, fade) };
    if on {
        tracing::info!(
            "trees: imposter-to-3D crossfade lengthened from 5 m to {:.0} m (LARP_TREE_FADE=0 for stock)",
            fade.meters()
        );
    }
    on
}

unsafe fn install_at(base: usize, fade: Fade) -> bool {
    let want_const = fade.meters().to_le_bytes();
    // SAFETY: caller guarantees `base` is the mapped retail image.
    if unsafe { !matches(base + LOAD, &STOCK) || !matches(base + fade.constant_rva(), &want_const) } {
        tracing::warn!("trees: unexpected fade bytes or constant, kept at stock 5 m");
        return false;
    }
    // SAFETY: verified retail bytes; no title code is running yet.
    match unsafe { larp_loader::patch(base + LOAD, &STOCK, fade.bytes()) } {
        Ok(()) if unsafe { matches(base + LOAD, fade.bytes()) } => true,
        Ok(()) => {
            tracing::warn!("trees: fade patch did not stick, kept at stock 5 m");
            false
        }
        Err(error) => {
            tracing::warn!("trees: fade patch failed ({error}), kept at stock 5 m");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_no_leaves_the_far_change_alone() {
        for (raw, times) in [(None, 2.0), (Some(""), 2.0), (Some("2"), 2.0), (Some(" 4 "), 4.0), (Some("0"), 1.0), (Some("off"), 1.0), (Some("1"), 1.0)] {
            assert_eq!(far_times(raw), times, "{raw:?}");
        }
    }

    #[test]
    fn choice_parses_default_and_overrides() {
        assert_eq!(choice(None), Some(Fade::Ten));
        assert_eq!(choice(Some("")), Some(Fade::Ten));
        assert_eq!(choice(Some("1")), Some(Fade::Ten));
        assert_eq!(choice(Some("10")), Some(Fade::Ten));
        assert_eq!(choice(Some(" 15 ")), Some(Fade::Fifteen));
        assert_eq!(choice(Some("15m")), Some(Fade::Fifteen));
        assert_eq!(choice(Some("0")), None);
        assert_eq!(choice(Some("5")), None);
        assert_eq!(choice(Some("off")), None);
        assert_eq!(choice(Some("false")), None);
        assert_eq!(choice(Some("stock")), None);
        assert_eq!(choice(Some("bogus")), Some(Fade::Ten));
    }

    #[test]
    fn rip_relative_loads_point_to_the_game_constants() {
        for fade in [Fade::Ten, Fade::Fifteen] {
            let b = fade.bytes();
            assert_eq!(&b[..4], &[0xc5, 0xfa, 0x10, 0x05]);
            assert_eq!(b[8], 0x90);
            let disp = i32::from_le_bytes(b[4..8].try_into().unwrap()) as isize;
            let target = (LOAD as isize + 8 + disp) as usize;
            assert_eq!(target, fade.constant_rva());
        }
    }

    #[test]
    fn only_the_retail_build_is_supported() {
        assert!(supported(BUILD));
        assert!(supported(&BUILD.to_ascii_uppercase()));
        assert!(!supported(&"0".repeat(64)));
        assert!(!supported(""));
    }

    #[test]
    fn non_retail_image_is_left_untouched() {
        let image = vec![0u8; FIFTEEN + 16];
        assert!(!unsafe { install_at(image.as_ptr() as usize, Fade::Ten) });
        assert!(image.iter().all(|&b| b == 0));
    }

    #[test]
    fn matching_image_is_patched_for_both_lengths() {
        for fade in [Fade::Ten, Fade::Fifteen] {
            let mut image = vec![0u8; FIFTEEN + 16];
            image[LOAD..LOAD + 9].copy_from_slice(&STOCK);
            image[fade.constant_rva()..fade.constant_rva() + 4].copy_from_slice(&fade.meters().to_le_bytes());
            assert!(unsafe { install_at(image.as_ptr() as usize, fade) });
            assert_eq!(&image[LOAD..LOAD + 9], fade.bytes());
            assert_eq!(
                &image[fade.constant_rva()..fade.constant_rva() + 4],
                &fade.meters().to_le_bytes()
            );
        }
    }
}
