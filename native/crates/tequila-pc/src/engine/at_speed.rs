//! Texture upgrades at driving speed. Adapted from LarpSandwich Native by MochaMishu
//! (engine/at_speed.rs, after VK v0.9.2, GPL-3.0-or-later).
//!
//! Streaming grades run from 0 (coarsest) to 3. The title's upgrade limiter can
//! return 0 even for a 2 -> 3 request. Keep existing detail when upgrades are
//! constrained, while still allowing real eviction requests through unchanged.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

// cmp cl, dl; ja +3; mov eax, ecx; ret; cmp byte ptr [driving], 1
const MAY: usize = 0x4FC_AB50;
const ENTRY: [u8; 14] = [0x38, 0xD1, 0x77, 0x03, 0x89, 0xC8, 0xC3, 0x80, 0x3D, 0xBF, 0xCC, 0x90, 0x04, 0x01];
// The engine snapshots this state for all streaming workers once a frame.
const SPEED: usize = 0x98D_7810;
const DRIVING: usize = 0x98D_781D;
const MARK: usize = 0x98D_7820;
const LIMIT: usize = 0x98D_7830;
const RADIUS: usize = 0xC8;
const LARGE: f32 = 7.0;

const GAME: u8 = 0;
const SOFT: u8 = 1;
const FINE: u8 = 2;
const FOLLOW: u8 = 3;
static MENU: AtomicU8 = AtomicU8::new(GAME);
static HOOK: OnceLock<(usize, u8)> = OnceLock::new();

fn menu_mode(value: Option<f64>) -> u8 {
    match value {
        Some(0.0) => GAME,
        Some(_) => FINE,
        None => GAME,
    }
}

pub(super) fn sharper(value: Option<f64>) {
    MENU.store(menu_mode(value), Relaxed);
}

pub(super) fn installed() -> bool {
    HOOK.get().is_some()
}

/// None leaves RC2's Sharper Textures path alone.
fn configured(value: Option<&str>) -> Option<u8> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("off" | "0" | "false" | "no") => None,
        Some("game") => Some(GAME),
        Some("soft" | "1" | "on") => Some(SOFT),
        Some("fine" | "2") => Some(FINE),
        None => Some(FOLLOW),
        Some(word) => {
            tracing::warn!("LARP_TEXTURES_AT_SPEED={word:?} ignored, use soft, fine, game or off");
            Some(FOLLOW)
        }
    }
}

/// Start at the title's limit so no object loses detail earlier. Spread the
/// transition over the next 20%, with a stable threshold for each object.
fn on_ramp(thing: usize, speed: f32, limit: f32) -> bool {
    let place = if thing == 0 { 0.5 } else { ((thing as u64 >> 4).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40) as f32 / (1u64 << 24) as f32 };
    speed >= limit * (1.0 + 0.2 * place)
}

fn upgrade(mode: u8, wanted: u8, now: u8, large: bool, marked: bool, tight: bool) -> u8 {
    let game = if !large {
        0
    } else if marked {
        1
    } else {
        wanted.min(2)
    };
    match mode {
        GAME => game,
        _ if tight => game.max(now),
        SOFT if !large => wanted.min(2),
        _ => wanted,
    }
}

/// # Safety
/// `state` points to the title's driving snapshot at SPEED. A non-null `thing` has
/// a readable radius at RADIUS throughout this call.
unsafe fn grade(state: usize, mode: u8, wanted: u8, now: u8, thing: usize, tight: impl FnOnce() -> bool) -> u8 {
    if wanted <= now {
        return wanted;
    }
    // SAFETY: the title provides its frame snapshot and either a live object or null.
    // Leave the shared limit alone, as it also decides which reads are urgent.
    unsafe {
        if ((state + (DRIVING - SPEED)) as *const u8).read_volatile() != 1 {
            return wanted;
        }
        let speed = (state as *const f32).read_volatile();
        let limit = ((state + (LIMIT - SPEED)) as *const f32).read_volatile();
        // The title's vucomiss / jb also skips the object read for unordered operands.
        if speed < limit || speed.is_nan() || limit.is_nan() {
            return wanted;
        }
        let tight = mode != GAME && tight();
        if !tight && (mode == FINE || (mode == SOFT && !on_ramp(thing, speed, limit))) {
            return wanted;
        }
        let radius = if thing == 0 { 0.0 } else { ((thing + RADIUS) as *const f32).read_unaligned() };
        let marked = ((state + (MARK - SPEED)) as *const u8).read_volatile() != 0;
        upgrade(mode, wanted, now, radius >= LARGE || radius.is_nan(), marked, tight)
    }
}

extern "system" fn becomes(wanted: u8, now: u8, thing: usize) -> u32 {
    let Some(&(state, mode)) = HOOK.get() else { return wanted.into() };
    let mode = if mode == FOLLOW { MENU.load(Relaxed) } else { mode };
    // SAFETY: the title calls the replacement with its own object and the installed snapshot.
    unsafe { grade(state, mode, wanted, now, thing, super::texture_distance::tight) }.into()
}

/// # Safety
/// The verified title is idle at `base`, before its streaming workers start.
pub(super) unsafe fn install(base: usize) {
    let Some(mode) = configured(std::env::var("LARP_TEXTURES_AT_SPEED").ok().as_deref()) else { return };
    // SAFETY: the whole function is replaced, with the same arguments and result.
    // The old Sharper Textures comparison at +0x4FCAB68 lies outside the entry.
    if let Err(why) = unsafe { larp_loader::replace(base + MAY, &ENTRY, becomes as *const () as usize) } {
        tracing::warn!("textures at speed: {why}, keeping Sharper Textures");
        return;
    }
    let _ = HOOK.set((base + SPEED, mode));
    tracing::info!("textures at speed: installed (LARP_TEXTURES_AT_SPEED, 0 restores Sharper Textures)");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driving_overrides_leave_a_separate_rollback() {
        assert_eq!(configured(None), Some(FOLLOW));
        for off in [" OFF ", "0", "false", "no"] {
            assert_eq!(configured(Some(off)), None);
        }
        for (text, mode) in [("game", GAME), ("soft", SOFT), ("1", SOFT), ("2", FINE), (" FINE ", FINE), ("?", FOLLOW)] {
            assert_eq!(configured(Some(text)), Some(mode));
        }
        assert_eq!([None, Some(0.0), Some(1.0)].map(menu_mode), [GAME, GAME, FINE]);
    }

    #[test]
    fn even_under_pressure_an_upgrade_never_discards_a_resident_level() {
        for (large, mark, original, soft) in [(false, false, 0, 2), (false, true, 0, 2), (true, false, 2, 3), (true, true, 1, 3)] {
            assert_eq!(upgrade(GAME, 3, 2, large, mark, false), original);
            assert_eq!(upgrade(SOFT, 3, 0, large, mark, false), soft);
            assert_eq!(upgrade(FINE, 3, 0, large, mark, false), 3);
            for mode in [SOFT, FINE] {
                for wanted in 1..=3 {
                    for now in 0..wanted {
                        let held = upgrade(mode, wanted, now, large, mark, true);
                        assert_eq!(held, original.min(wanted).max(now));
                        assert!((now..=wanted).contains(&upgrade(mode, wanted, now, large, mark, false)));
                    }
                }
            }
        }
    }

    #[test]
    fn driving_snapshot_respects_speed_radius_and_real_downgrades() {
        #[repr(align(4))]
        struct State([u8; LIMIT - SPEED + 4]);
        let check = |driving, speed: f32, limit: f32, radius: Option<f32>, mode, wanted, now, tight| {
            let mut state = State([0; LIMIT - SPEED + 4]);
            state.0[..4].copy_from_slice(&speed.to_le_bytes());
            state.0[DRIVING - SPEED] = driving;
            state.0[LIMIT - SPEED..].copy_from_slice(&limit.to_le_bytes());
            let mut thing = [0u8; RADIUS + 4];
            let at = radius.map_or(0, |r| {
                thing[RADIUS..].copy_from_slice(&r.to_le_bytes());
                thing.as_ptr().addr()
            });
            // SAFETY: both the aligned snapshot and the optional object are local to this call.
            unsafe { grade(state.0.as_ptr().addr(), mode, wanted, now, at, || tight) }
        };
        for (driving, speed, limit) in [(0, 40.0, 28.0), (2, 40.0, 28.0), (1, 27.9, 28.0), (1, f32::NAN, 28.0), (1, 30.0, f32::NAN)] {
            assert_eq!(check(driving, speed, limit, None, SOFT, 3, 1, true), 3);
            assert_eq!(check(driving, speed, limit, None, SOFT, 3, 1, false), 3);
        }
        for (radius, large) in [(None, false), (Some(6.999), false), (Some(7.0), true), (Some(f32::NAN), true)] {
            assert_eq!(check(1, 28.0, 28.0, radius, GAME, 3, 2, false), if large { 2 } else { 0 });
            assert_eq!(check(1, 40.0, 28.0, radius, SOFT, 3, 1, false), if large { 3 } else { 2 });
            assert_eq!(check(1, 40.0, 28.0, radius, FINE, 3, 2, false), 3);
            assert_eq!(check(1, 28.0, 28.0, radius, SOFT, 3, 2, true), 2);
            assert_eq!(check(1, 40.0, 28.0, radius, FINE, 1, 3, true), 1);
            assert_eq!(check(1, 40.0, 28.0, radius, SOFT, 3, 3, false), 3);
        }
    }

    #[test]
    fn the_ramp_is_stable_per_object_and_tracks_the_engine_limit() {
        let things = (0..4096).map(|n| 0x2_4000_0000 + n * 0x1a0);
        for (speed, expected) in [(27.9, 0.0), (29.4, 0.25), (30.8, 0.5), (32.2, 0.75), (34.0, 1.0)] {
            let n = things.clone().filter(|&t| on_ramp(t, speed, 28.0)).count();
            assert!((n as f32 / 4096.0 - expected).abs() < 0.02);
            assert!(things.clone().all(|t| on_ramp(t, speed, 28.0) == on_ramp(t, speed * 2.0, 56.0)));
        }
    }

    #[test]
    #[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM), no title code is run"]
    fn retail_entry_is_disjoint_from_the_old_speed_comparison() {
        let base = super::super::program_tests::lay_out().base;
        // SAFETY: independent idle copy of the verified retail image.
        unsafe {
            super::super::finer::install(base).unwrap();
            let byte = (base + MAY + ENTRY.len() - 1) as *mut u8;
            *byte ^= 1;
            install(base);
            *byte ^= 1;
            assert!(super::super::image::matches(base, MAY, &ENTRY));
            install(base);
            if configured(std::env::var("LARP_TEXTURES_AT_SPEED").ok().as_deref()).is_some() {
                assert!(super::super::image::matches(base, MAY, &[0xE9]));
            } else {
                assert!(super::super::image::matches(base, MAY, &ENTRY));
            }
        }
    }
}
