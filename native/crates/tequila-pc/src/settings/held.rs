//! Values Tequila holds back, whatever the file says: levels of the engine's own settings that break the picture on this build, and what of the
//! engine's own does not fit an upscaler of ours. The same rules, switches and words as in Tequila's `larp-hle` `settings.rs` (there partly adapted
//! from larp-more-better v0.6.3, GPL-3.0-or-later), so that one file gives one picture in both ways to run the game.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::*};
use std::sync::{Mutex, OnceLock, PoisonError};

mod tex_upgrades;

/// What lets a value through, and when a value is held.
struct Rule {
    key: &'static str,
    /// The variable that lets it run (`1`).
    free: &'static str,
    held: Held,
    why: &'static str,
}

enum Held {
    /// More than this is made this, also of the engine's own.
    AtMost(f64),
    /// The same, and nothing chosen counts as too much.
    Always(f64),
    /// No more than the engine has by itself.
    AtItsOwn,
}

const RULES: &[Rule] = &[
    Rule { key: "global_illumination_quality", free: "LARP_RT_GI_ULTRA", held: Held::AtMost(2.0), why: "above it outdoor white fog appears" },
    Rule { key: "directional_screen_space_shadow_quality", free: "LARP_SSS_ABOVE_OFF", held: Held::AtMost(0.0), why: "above it shadows clip on cars, peds and edges" },
    Rule { key: "vrs_enabled", free: "LARP_VRS_ALLOW", held: Held::AtMost(0.0), why: "coarse 2x2 shading destabilizes shadow edges and reflections" },
    Rule { key: "tree_tessellation_enabled", free: "LARP_TREE_TESSELLATION_ALLOW", held: Held::Always(0.0), why: "it can cause flickering trees" },
    Rule {
        key: "volumetrics_raymarch_resolution_unclamped",
        free: "LARP_VOLUMETRICS_UNCLAMPED_ALLOW",
        held: Held::AtMost(0.0),
        why: "that keeps volumetric occlusion aligned under DLSS",
    },
    Rule { key: "tree_quality", free: "LARP_TREES_ABOVE_RETAIL", held: Held::AtItsOwn, why: "trees vanish above it" },
    Rule { key: "imposter_quality", free: "LARP_TREES_ABOVE_RETAIL", held: Held::AtItsOwn, why: "trees vanish above it" },
    Rule { key: "alpha_transmission", free: "LARP_THIN_LIGHT_ABOVE_RETAIL", held: Held::AtItsOwn, why: "faces fill with coloured noise above it" },
];

/// Above the engine's own level (Low) a Radeon stops answering, most likely in the trace of the lamps' shadows: RX 7900 XT and RX 9070 XT in v1.0.0, always
/// at `96ccb14ef981fd85` and `0e64f14fae060d04`, the first two programs of it. Held until that is mended. (Every other card traces them.)
const LAMPS_ON_RADEON: Rule = Rule {
    key: "rt_local_shadows",
    free: "LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL",
    held: Held::AtItsOwn,
    why: "above it Radeon cards can stop answering",
};

/// Trees above the engine's own level are safe: whoever mends the engine's code for that says so ([`trees_mended`]).
static TREES: AtomicBool = AtomicBool::new(false);

/// The engine's code is changed so that trees above its own level stay. (Before the engine makes its first settings current.)
pub(crate) fn trees_mended() {
    TREES.store(true, Release);
}

fn yes(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| opted_in(name, &v))
}

// larp-hle's settings::floor only accepts a literal 1 for these overrides.
fn opted_in(name: &str, value: &str) -> bool {
    match name {
        "LARP_RT_GI_ULTRA" | "LARP_TREES_ABOVE_RETAIL"
        | "LARP_THIN_LIGHT_ABOVE_RETAIL" | "LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL" => value.trim() == "1",
        _ => ["1", "true", "on", "yes"].contains(&value.trim().to_ascii_lowercase().as_str()),
    }
}

fn no(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| ["0", "false", "off", "no"].contains(&v.trim().to_ascii_lowercase().as_str()))
}

/// Each switch is read once.
fn switch(name: &'static str, read: fn(&str) -> bool) -> bool {
    static READ: Mutex<Option<HashMap<&'static str, bool>>> = Mutex::new(None);
    *READ.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().entry(name).or_insert_with(|| read(name))
}

/// The value the engine gets for `key`: `chosen` by the player or none, `own` the engine's. None: its own stays.
pub(super) fn held(key: &'static str, chosen: Option<f64>, own: Option<f64>) -> Option<f64> {
    if key == "async_compute_enabled" {
        let on = preferred();
        TOLD.store(on.into(), Relaxed);
        return async_compute(chosen, crate::engine::threads::expanded(), has_queues(), automatic(on, checked_policy()));
    }
    if key == "manual_mip_bias" && chosen.is_none() && own.is_some_and(|v| v < 0.0) && leaves_bias_out() {
        // (Made for the console's own upscaler, it draws fine patterns too sharp for ours.)
        return Some(0.0);
    }
    if let Some(step) = tex_upgrades::floor(key, chosen, own) {
        return Some(step);
    }
    // (The engine without its own anti-aliasing does not shake its camera, and an upscaler of ours needs that.)
    if key == "taa" && chosen == Some(0.0) && ours_makes_it_large() && !switch("LARP_ALLOW_TAA_OFF", |n| std::env::var(n).is_ok_and(|v| v.trim() == "1")) {
        return Some(1.0);
    }
    // (The card is chosen long before the engine makes its first settings current, and this one only counts then.)
    if key == LAMPS_ON_RADEON.key {
        return lamps(crate::render::is_radeon(), chosen, own, |free| switch(free, yes));
    }
    let trees = TREES.load(Acquire) && matches!(key, "tree_quality" | "imposter_quality");
    let now = by_rules(key, chosen, own, |free| trees || switch(free, yes));
    match key {
        "directional_shadow_quality" if switch("LARP_SUN_SHADOWS_MEDIUM", yes) || switch("LARP_SUN_SHADOWS_ABOVE_MEDIUM", no) => at_most(now, own, 1.0),
        "shadow_soft_shadows" if switch("LARP_SOFT_SHADOWS_LOW", yes) || switch("LARP_SOFT_SHADOWS_ABOVE_LOW", no) => at_most(now, own, 0.0),
        _ => now,
    }
}

/// Asked once a frame: whether the engine has to hear anew how many textures it may sharpen a frame, as the room on the card changed and the player
/// says nothing about it. (Nobody holds the settings.)
pub(super) fn tex_upgrades_turn() -> bool {
    tex_upgrades::turns() && super::value_of(tex_upgrades::KEY).is_none()
}

/// Whether the title computes beside the graphics queue where the player says nothing, and the end of a frame does not run beside the next one
/// ([`ours`]). It takes the title's own five recording threads, so this also settles how many there are: [`begins_async`].
const ASYNC_BY_ITSELF: bool = true;

/// `LARP_PC_ASYNC_POLICY=0` restores the settings-only startup prediction and the old RR preference during play.
fn checked_policy() -> bool {
    static CHECKED: OnceLock<bool> = OnceLock::new();
    *CHECKED.get_or_init(|| !no("LARP_PC_ASYNC_POLICY"))
}

fn preferred() -> bool {
    let beside = if checked_policy() { crate::render::will_end_beside() } else { crate::render::ends_beside() };
    ours(ASYNC_BY_ITSELF, beside)
}

/// Some builds start with async already on. Giving way to overlap must write off in that case too.
fn automatic(on: bool, checked: bool) -> Option<f64> {
    if on { Some(1.0) } else { checked.then_some(0.0) }
}

/// The end of a frame beside the next one wants the card's units for computing at the same time as the title's own work there, and brings more: with
/// both a frame takes longer than with that alone.
fn ours(by_itself: bool, ends_beside: bool) -> bool {
    by_itself && !ends_beside
}

/// What [`ours`] was when the engine last heard of it, or was to (2: never).
static TOLD: AtomicU8 = AtomicU8::new(2);

/// Asked once a frame: whether the engine has to hear anew whether it computes beside the graphics queue, as the player's other settings changed what
/// is best, and he says nothing about this one. (Nobody holds the settings.)
pub(super) fn async_turns() -> bool {
    if !ASYNC_BY_ITSELF {
        return false;
    }
    let now = preferred();
    if !turned(TOLD.swap(now.into(), Relaxed), now) || super::value_of("async_compute_enabled").is_some() {
        return false;
    }
    let waits = async_waits();
    if now && let Some(why) = waits {
        tracing::info!("settings: asynchronous compute would be worth it with these settings: from the next start on, {why}");
    }
    waits.is_none()
}

fn turned(told: u8, now: bool) -> bool {
    told != 2 && told != u8::from(now)
}

/// `LARP_ASYNC_COMPUTE=0` leaves graphics queues for all: there is nothing beside them.
fn has_queues() -> bool {
    static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAS.get_or_init(crate::render::submit::computes_beside)
}

// As in larp-hle's effective_block_value_with: the engine has only twelve
// context slots. Keep its settings in step with the switch in engine/threads.
fn async_compute(chosen: Option<f64>, expanded: bool, queues: bool, by_itself: Option<f64>) -> Option<f64> {
    if expanded || !queues { Some(0.0) } else { chosen.or(by_itself) }
}

fn at_start(chosen: Option<f64>, queues: bool, by_itself: bool) -> bool {
    queues && chosen.map_or(by_itself, |v| v != 0.0)
}

/// Whether the title is to begin with asynchronous compute. That is settled together with the number of its recording threads, before it runs: with
/// more than its own five there are no places for the contexts of it.
pub(crate) fn begins_async() -> bool {
    at_start(super::value_of("async_compute_enabled"), has_queues(), ours(ASYNC_BY_ITSELF, crate::render::will_end_beside()))
}

/// Why a change of that setting does not count in this run, if it does not.
pub(super) fn async_waits() -> Option<&'static str> {
    waits(crate::engine::threads::expanded(), crate::engine::threads::counted(), has_queues())
}

fn waits(expanded: bool, counted: bool, queues: bool) -> Option<&'static str> {
    match (expanded, counted, queues) {
        (.., false) => Some("and only without LARP_ASYNC_COMPUTE=0"),
        (true, true, _) => Some("and only if no more than five recording threads are asked for"),
        (true, false, _) => Some("with the title's own five recording threads instead of eight"),
        (false, ..) => None,
    }
}

fn at_most(chosen: Option<f64>, own: Option<f64>, most: f64) -> Option<f64> {
    if chosen.or(own).is_some_and(|v| v > most) { Some(most) } else { chosen }
}

fn by_rules(key: &str, chosen: Option<f64>, own: Option<f64>, free: impl Fn(&'static str) -> bool) -> Option<f64> {
    RULES.iter().find(|rule| rule.key == key).map_or(chosen, |rule| by_rule(rule, chosen, own, free))
}

/// How far the lamps' shadows are traced ([`LAMPS_ON_RADEON`]).
fn lamps(radeon: bool, chosen: Option<f64>, own: Option<f64>, free: impl Fn(&'static str) -> bool) -> Option<f64> {
    if radeon { by_rule(&LAMPS_ON_RADEON, chosen, own, free) } else { chosen }
}

fn by_rule(rule: &Rule, chosen: Option<f64>, own: Option<f64>, free: impl Fn(&'static str) -> bool) -> Option<f64> {
    let now = match rule.held {
        Held::AtMost(most) => at_most(chosen, own, most),
        Held::Always(most) => at_most(chosen, own, most).or(Some(most)),
        Held::AtItsOwn => match (chosen, own) {
            (Some(c), Some(o)) if c > o => Some(o),
            _ => chosen,
        },
    };
    if now == chosen || free(rule.free) {
        return chosen;
    }
    // (Not of what is held as it would be anyway.)
    if chosen.or(own).zip(now).is_some_and(|(would, is)| would != is) {
        static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        if !said.contains(&rule.key) {
            said.push(rule.key);
            tracing::info!("settings: {} is held at {}: {} ({}=1 lets it run)", rule.key, now.unwrap_or_default(), rule.why, rule.free);
        }
    }
    now
}

fn ours_makes_it_large() -> bool {
    crate::render::upscaler::part().is_some()
}

fn leaves_bias_out() -> bool {
    static KEPT: OnceLock<bool> = OnceLock::new();
    !*KEPT.get_or_init(|| std::env::var("LARP_TITLE_MIP_BIAS").is_ok_and(|v| v.trim() == "1")) && ours_makes_it_large()
}

/// Dynamic floor (`2..=3`) for `lens_flares_screen_res_div_exponent` so BrightPass stays `<= 270px` tall
/// at >1080p or with external upscalers (prevents oversized night starbursts without crushing flares to 135px
/// at 1080p/4K with DLSS; Issue #129 by wbkepler, adapted from larp-more-better ce391be/fb6174f/9fc9098
/// and neon-flamingo 534a9de/55dab14).
pub(super) fn lens_flares_min_div((out_w, out_h): (u32, u32), external_upscaler: bool) -> u32 {
    let (pw, ph) = if external_upscaler { (out_w, out_h) } else { (out_w * 2 / 3, out_h * 2 / 3) };
    let mut div = 2u32;
    while div < 3 && (ph >> div) > 270 {
        div += 1;
    }
    while div > 2 && (pw.max(ph) >> div) < 128 {
        div -= 1;
    }
    div
}

fn lens_flares_held_with(
    chosen: Option<f64>,
    own: f64,
    output: Option<(u32, u32)>,
    external_upscaler: bool,
    allow_above_retail: bool,
) -> Option<f64> {
    if allow_above_retail {
        return chosen;
    }
    let Some(size) = output else { return chosen };
    let floor = f64::from(lens_flares_min_div(size, external_upscaler));
    let want = chosen.unwrap_or(own);
    if want < floor {
        Some(floor)
    } else {
        chosen
    }
}

pub(super) fn lens_flares_held(chosen: Option<f64>, own: f64, output: Option<(u32, u32)>) -> Option<f64> {
    let allow = switch("LARP_LENS_FLARES_ABOVE_RETAIL", |n| std::env::var(n).is_ok_and(|v| v.trim() == "1"));
    let external = ours_makes_it_large();
    let res = lens_flares_held_with(chosen, own, output, external, allow);
    if res != chosen && let Some(size) = output {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            let floor = res.unwrap_or_default();
            let want = chosen.unwrap_or(own);
            tracing::info!(
                "settings: lens_flares_screen_res_div_exponent is held at {floor} (from {want}) for {}x{}: keeps night lens flares retail-sized (LARP_LENS_FLARES_ABOVE_RETAIL=1 lets it run)",
                size.0,
                size.1
            );
        }
    }
    res
}

/// What a change of the upscaler changes of the engine's own settings.
pub(super) const BY_UPSCALER: [&str; 3] = ["taa", "manual_mip_bias", "lens_flares_screen_res_div_exponent"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_trees_release_both_quality_settings() {
        let _alone = crate::settings::alone();
        let before = TREES.load(Acquire);
        trees_mended();
        let keys = ["tree_quality", "imposter_quality"];
        let released = keys.map(|key| held(key, Some(3.0), Some(1.0)));
        TREES.store(before, Release);
        assert_eq!(released, [Some(3.0); 2]);
        for key in keys {
            assert_eq!(by_rules(key, Some(3.0), Some(1.0), |_| false), Some(1.0));
        }
    }

    #[test]
    fn only_the_classic_flag_switches_accept_words() {
        for rule in RULES {
            assert!(opted_in(rule.free, " 1 "));
            assert!(!opted_in(rule.free, "0"));
            let words = matches!(rule.free, "LARP_SSS_ABOVE_OFF" | "LARP_VRS_ALLOW" | "LARP_TREE_TESSELLATION_ALLOW" | "LARP_VOLUMETRICS_UNCLAMPED_ALLOW");
            for value in ["yes", " ON ", "true"] {
                assert_eq!(opted_in(rule.free, value), words, "{}", rule.free);
            }
        }
    }

    #[test]
    fn extra_recording_threads_hold_async_compute_off_even_after_an_edit() {
        for chosen in [None, Some(1.0), Some(0.0), None] {
            for by_itself in [None, Some(0.0), Some(1.0)] {
                assert_eq!(async_compute(chosen, true, true, by_itself), Some(0.0));
                assert_eq!(async_compute(chosen, false, false, by_itself), Some(0.0));
            }
            assert_eq!(async_compute(chosen, false, true, None), chosen);
        }
    }

    #[test]
    fn the_player_s_word_for_async_compute_comes_before_ours() {
        assert_eq!([None, Some(0.0), Some(1.0)].map(|chosen| async_compute(chosen, false, true, Some(1.0))), [Some(1.0), Some(0.0), Some(1.0)]);
        assert_eq!([None, Some(0.0), Some(1.0)].map(|chosen| at_start(chosen, true, true)), [true, false, true]);
        assert_eq!([None, Some(0.0), Some(1.0)].map(|chosen| at_start(chosen, true, false)), [false, false, true]);
        assert_eq!([None, Some(0.0), Some(1.0)].map(|chosen| at_start(chosen, false, true)), [false; 3]);
    }

    #[test]
    fn async_compute_gives_way_to_the_end_of_a_frame_beside_the_next() {
        assert_eq!([(false, false), (false, true), (true, false), (true, true)].map(|(by_itself, beside)| ours(by_itself, beside)), [false, false, true, false]);
        // With it the player's own word still counts, and at the start it settles the threads too.
        assert_eq!([None, Some(1.0)].map(|chosen| async_compute(chosen, false, true, automatic(ours(true, true), false))), [None, Some(1.0)]);
        assert_eq!([None, Some(1.0)].map(|chosen| async_compute(chosen, false, true, automatic(ours(true, true), true))), [Some(0.0), Some(1.0)]);
        assert_eq!([None, Some(1.0)].map(|chosen| at_start(chosen, true, ours(true, true))), [false, true]);
        // The engine hears of a change once, and of none before it had a first value.
        assert_eq!([(2, true), (2, false), (0, false), (1, true), (0, true), (1, false)].map(|(told, now)| turned(told, now)), [false, false, false, false, true, true]);
    }

    #[test]
    fn the_menu_says_when_async_compute_waits_for_the_next_start() {
        assert_eq!([waits(false, false, true), waits(false, true, true)], [None; 2]);
        let whys = [waits(true, false, true), waits(true, true, true), waits(false, false, false)].map(|w| w.expect("it is held at off"));
        assert!(whys[0].contains("instead of eight") && whys[1].contains("asked for") && whys[2].contains("LARP_ASYNC_COMPUTE"));
    }

    #[test]
    fn broken_levels_are_held_unless_a_switch_lets_them_run() {
        let of = |key, chosen, own| by_rules(key, chosen, own, |_| false);
        // (The same cases as Tequila's `ultra_safety_clamps_hold_broken_tiers_and_honor_opt_outs` and the two beside it.)
        assert_eq!(of("rt_directional_shadows", Some(3.0), Some(0.0)), Some(3.0));
        assert_eq!(of("rt_directional_shadows", None, Some(0.0)), None);
        assert_eq!(of("global_illumination_quality", Some(3.0), Some(1.0)), Some(2.0));
        assert_eq!(of("global_illumination_quality", Some(1.0), Some(3.0)), Some(1.0));
        assert_eq!(of("alpha_transmission", Some(2.0), Some(1.0)), Some(1.0));
        assert_eq!(of("alpha_transmission", Some(0.0), Some(1.0)), Some(0.0));
        assert_eq!(of("rt_local_shadows", Some(3.0), Some(0.0)), Some(3.0));
        assert_eq!(of("tree_quality", Some(2.0), Some(1.0)), Some(1.0));
        assert_eq!(of("vrs_enabled", Some(1.0), Some(0.0)), Some(0.0));
        assert_eq!(of("tree_tessellation_enabled", None, Some(1.0)), Some(0.0));
        assert_eq!(of("tree_tessellation_enabled", None, None), Some(0.0));
        assert_eq!(of("water_quality", Some(3.0), Some(1.0)), Some(3.0));
        for rule in RULES {
            assert_eq!(by_rules(rule.key, Some(3.0), Some(1.0), |free| free == rule.free), Some(3.0), "{}", rule.key);
            assert!(larp_game::settings::SETTINGS.iter().any(|s| s.key == rule.key), "{}", rule.key);
        }
        assert!(BY_UPSCALER.iter().all(|key| larp_game::settings::SETTINGS.iter().any(|s| s.key == *key)));
    }

    #[test]
    fn the_lamps_shadows_stay_at_the_engine_s_own_on_a_radeon_only() {
        let key = "rt_local_shadows";
        assert!(larp_game::settings::SETTINGS.iter().any(|s| s.key == key) && LAMPS_ON_RADEON.key == key);
        for level in [1.0, 2.0, 3.0] {
            assert_eq!(lamps(true, Some(level), Some(0.0), |_| false), Some(0.0), "{level}");
            assert_eq!(lamps(false, Some(level), Some(0.0), |_| false), Some(level), "{level}");
            // The switch lets them run, and only its own.
            assert_eq!(lamps(true, Some(level), Some(0.0), |free| free == "LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL"), Some(level), "{level}");
            assert_eq!(lamps(true, Some(level), Some(0.0), |free| free != "LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL"), Some(0.0), "{level}");
        }
        // What the engine has by itself, or the player leaves alone, stays.
        assert_eq!([lamps(true, Some(0.0), Some(0.0), |_| false), lamps(true, None, Some(0.0), |_| false)], [Some(0.0), None]);
        assert!(opted_in(LAMPS_ON_RADEON.free, "1") && ["0", "on", "yes", "true"].iter().all(|v| !opted_in(LAMPS_ON_RADEON.free, v)));
    }

    #[test]
    fn lens_flares_min_div_matches_issue_129_table() {
        assert_eq!(lens_flares_min_div((1280, 720), true), 2);
        assert_eq!(lens_flares_min_div((1920, 1080), true), 2);
        assert_eq!(lens_flares_min_div((2560, 1440), true), 3);
        assert_eq!(lens_flares_min_div((3440, 1440), true), 3);
        assert_eq!(lens_flares_min_div((3840, 2160), true), 3);
        assert_eq!(lens_flares_min_div((1920, 1080), false), 2);
        assert_eq!(lens_flares_min_div((2560, 1440), false), 2);
        assert_eq!(lens_flares_min_div((3840, 2160), false), 3);
    }

    #[test]
    fn lens_flares_held_clamps_relaxes_and_respects_opt_out() {
        // Engine default (own = 2.0) and explicit lower choices clamp up to min_div.
        assert_eq!(lens_flares_held_with(None, 2.0, Some((2560, 1440)), true, false), Some(3.0));
        assert_eq!(lens_flares_held_with(Some(0.0), 2.0, Some((3840, 2160)), true, false), Some(3.0));
        assert_eq!(lens_flares_held_with(Some(1.0), 2.0, Some((1920, 1080)), true, false), Some(2.0));
        assert_eq!(lens_flares_held_with(Some(2.0), 2.0, Some((1920, 1080)), true, false), Some(2.0));
        // Coarser user choices are preserved.
        assert_eq!(lens_flares_held_with(Some(4.0), 2.0, Some((3840, 2160)), true, false), Some(4.0));
        // Turning off the external upscaler at 1440p relaxes the floor back to None.
        assert_eq!(lens_flares_held_with(None, 2.0, Some((2560, 1440)), false, false), None);
        // Opt-out disables the dynamic floor completely.
        assert_eq!(lens_flares_held_with(Some(0.0), 2.0, Some((3840, 2160)), true, true), Some(0.0));
        assert_eq!(lens_flares_held_with(None, 2.0, Some((3840, 2160)), true, true), None);
        // Unknown output leaves the choice untouched.
        assert_eq!(lens_flares_held_with(None, 2.0, None, true, false), None);
    }
}
