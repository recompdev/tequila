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
//! A number above 15 asks for a longer band still, at most [`MOST`] metres. The
//! title has no constant for it, so the load then reads a float of ours placed
//! within its reach. Only 10 and 15 m use the title's own constants; longer
//! bands have not been tried in the game. The distance at which the imposter
//! takes over is not changed: moved alone, it would pass the end of a tree's
//! last mesh and the tree would vanish in between (see `tree_quality.rs`).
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
/// The longest band that can be asked for, in metres.
const MOST: f32 = 100.0;

/// `vmovss xmm0, dword ptr [rip + (number - (at + 8))]; nop`: the nine bytes at
/// `at` reading the float at `number`, if it is within their reach.
fn load_from(at: usize, number: usize) -> Option<[u8; 9]> {
    let far = i32::try_from(number as i64 - (at + 8) as i64).ok()?;
    let [a, b, c, d] = far.to_le_bytes();
    Some([0xc5, 0xfa, 0x10, 0x05, a, b, c, d, 0x90])
}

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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fade {
    Ten,
    Fifteen,
    /// Above 15 and at most [`MOST`] metres.
    Longer(f32),
}

impl Fade {
    const fn meters(self) -> f32 {
        match self {
            Fade::Ten => 10.0,
            Fade::Fifteen => 15.0,
            Fade::Longer(meters) => meters,
        }
    }

    /// The title's own constant of this length and the load of it, if it has one.
    const fn title_s(self) -> Option<(usize, &'static [u8; 9])> {
        match self {
            Fade::Ten => Some((TEN, &PATCH_10M)),
            Fade::Fifteen => Some((FIFTEEN, &PATCH_15M)),
            Fade::Longer(_) => None,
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
        _ => match s.strip_suffix('m').unwrap_or(&s).parse::<f32>() {
            Ok(meters) if meters.is_finite() && meters > 15.0 => Some(Fade::Longer(meters.min(MOST))),
            _ => {
                tracing::warn!("trees: ignoring unknown LARP_TREE_FADE={raw:?}; using 10 m");
                Some(Fade::Ten)
            }
        },
    }
}

fn supported(hash: &str) -> bool {
    hash.eq_ignore_ascii_case(BUILD)
}

unsafe fn matches(at: usize, expected: &[u8]) -> bool {
    unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) == expected }
}

/// Lengthens the tree imposter-to-3D crossfade band from 5 m to 10 m unless
/// `LARP_TREE_FADE=0` / `5` / `off`, to 15 m with `15` and further, at most to
/// 100 m, with a larger number.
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
            "trees: imposter-to-3D crossfade lengthened from 5 m to {} m (LARP_TREE_FADE=0 for stock)",
            fade.meters()
        );
    }
    on
}

/// A float of ours holding `meters` where the load at `at` reaches it, and the
/// load of it.
fn ours(at: usize, meters: f32) -> Option<[u8; 9]> {
    let number = larp_loader::near_data(at, 4).ok()?;
    // SAFETY: four bytes of ours, which nothing reads yet.
    unsafe { (number as *mut f32).write(meters) };
    load_from(at, number)
}

unsafe fn install_at(base: usize, fade: Fade) -> bool {
    // SAFETY: caller guarantees `base` is the mapped retail image.
    if unsafe { !matches(base + LOAD, &STOCK) } {
        tracing::warn!("trees: unexpected fade bytes or constant, kept at stock 5 m");
        return false;
    }
    let new = match fade.title_s() {
        Some((constant, patch)) => {
            // SAFETY: as above.
            if unsafe { !matches(base + constant, &fade.meters().to_le_bytes()) } {
                tracing::warn!("trees: unexpected fade bytes or constant, kept at stock 5 m");
                return false;
            }
            *patch
        }
        None => match ours(base + LOAD, fade.meters()) {
            Some(patch) => patch,
            None => {
                tracing::warn!("trees: no room for the fade's length near the title, kept at stock 5 m");
                return false;
            }
        },
    };
    // SAFETY: verified retail bytes; no title code is running yet.
    match unsafe { larp_loader::patch(base + LOAD, &STOCK, &new) } {
        Ok(()) if unsafe { matches(base + LOAD, &new) } => true,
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
    fn only_a_number_above_15_asks_for_a_longer_band() {
        for (raw, meters) in [("16", 16.0), ("22.5", 22.5), (" 40M ", 40.0), ("100", 100.0), ("101", 100.0), ("1e30", 100.0)] {
            assert_eq!(choice(Some(raw)), Some(Fade::Longer(meters)), "{raw:?}");
        }
        for raw in ["12", "14.9", "-40", "inf", "nan", "40mm"] {
            assert_eq!(choice(Some(raw)), Some(Fade::Ten), "{raw:?}");
        }
        assert_eq!(choice(Some("15.0")), Some(Fade::Ten));
    }

    #[test]
    fn rip_relative_loads_point_to_the_game_constants() {
        for fade in [Fade::Ten, Fade::Fifteen] {
            let (constant, b) = fade.title_s().unwrap();
            assert_eq!(load_from(LOAD, constant), Some(*b), "{fade:?}");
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
            let (constant, patch) = fade.title_s().unwrap();
            let mut image = vec![0u8; FIFTEEN + 16];
            image[LOAD..LOAD + 9].copy_from_slice(&STOCK);
            image[constant..constant + 4].copy_from_slice(&fade.meters().to_le_bytes());
            assert!(unsafe { install_at(image.as_ptr() as usize, fade) });
            assert_eq!(&image[LOAD..LOAD + 9], patch);
            assert_eq!(&image[constant..constant + 4], &fade.meters().to_le_bytes());
        }
    }

    #[test]
    fn a_longer_band_is_read_from_a_float_of_ours() {
        let mut image = vec![0u8; LOAD + 16];
        image[LOAD..LOAD + 9].copy_from_slice(&STOCK);
        let base = image.as_ptr() as usize;
        assert!(unsafe { install_at(base, Fade::Longer(40.0)) });
        let code = &image[LOAD..LOAD + 9];
        assert_eq!(&code[..4], &PATCH_10M[..4]);
        assert_eq!(code[8], 0x90);
        let far = i32::from_le_bytes(code[4..8].try_into().unwrap());
        let number = (base + LOAD + 8).wrapping_add_signed(far as isize);
        // SAFETY: the float [`ours`] wrote, never freed.
        assert_eq!(unsafe { (number as *const f32).read() }, 40.0);
    }
}
