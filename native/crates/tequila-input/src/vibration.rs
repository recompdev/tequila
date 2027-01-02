//! How strongly the pads vibrate, and what makes them vibrate at all: Darner's nine settings, in its words. (Its `gameinput/vibration.rs`,
//! GPL-3.0-or-later.)
//!
//! The grips' strength counts for every pad's motors and a DualSense's haptics, the triggers' for the motors an Xbox pad has in them
//! ([`crate::impulse`]). With the first at zero the vehicle's feedback rests too: who turns the vibration off means all of it. The switches: the game's own rumble with a DualSense's haptics, and one for each case of the vehicle's feedback. All on and
//! at full without a setting. Read from Darner's `controls.ini` at the start; who changes one writes it down.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

/// The game's own strength.
pub const FULL: f32 = 100.0;
/// The most the grips' strength goes to: what the game asks for is weak on some pads (issues 92 and 614). No motor gets more than it can do.
pub const MOST: f32 = 200.0;

/// The `controls.ini` keys of the two strengths.
pub const STRENGTH_KEY: &str = "vibration_strength";
pub const TRIGGER_KEY: &str = "trigger_vibration_strength";
/// The `controls.ini` key of [`gentle`].
pub const GENTLE_KEY: &str = "trigger_vibration_gentle";

/// A situation that makes the pads vibrate, with its own switch.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    /// The game's own rumble (`SetRumble`) and a DualSense's haptic sounds.
    Game = 0,
    /// Impulse triggers: the braking hum and the ABS pulses (left trigger).
    Braking = 1,
    /// Impulse triggers: wheel spin at launch and drifts (right trigger).
    Traction = 2,
    /// Impulse triggers: a pulse at each upshift (right trigger).
    Shifts = 3,
    /// Impulse triggers: the shake of a damaged engine (right trigger).
    Damage = 4,
    /// Impulse triggers: a pulse on crashes, a sudden loss of speed (both).
    Crashes = 5,
    /// Impulse triggers: a pulse on landing after a jump (both).
    Landings = 6,
}

/// Every switch with its `controls.ini` key, in the menu's order.
pub const SOURCES: [(Source, &str); 7] = [
    (Source::Game, "vibration_game"),
    (Source::Braking, "vibration_braking"),
    (Source::Traction, "vibration_traction"),
    (Source::Shifts, "vibration_shifts"),
    (Source::Damage, "vibration_damage"),
    (Source::Crashes, "vibration_crashes"),
    (Source::Landings, "vibration_landings"),
];

/// Every switch on: today's behaviour.
const ALL_ON: u8 = (1 << SOURCES.len()) - 1;

/// The strengths now, as `f32` bits of a percentage.
static STRENGTH: AtomicU32 = AtomicU32::new(0x42C8_0000); // 100.0
static TRIGGER: AtomicU32 = AtomicU32::new(0x42C8_0000);
/// The switches now, a bit per [`Source`].
static ON: AtomicU8 = AtomicU8::new(ALL_ON);
static GENTLE: AtomicBool = AtomicBool::new(false);

/// The most the strength of `key` goes to. The triggers' ends at full: their shaking has its own gain.
pub fn most(key: &str) -> f32 {
    if key == STRENGTH_KEY { MOST } else { FULL }
}

/// The strength of `key` as written (`60`, `60%`): a whole percent from 0 to
/// its most; none when it is not a number.
pub fn parse(key: &str, text: &str) -> Option<f32> {
    let n = text.trim().trim_end_matches('%').trim().parse::<f32>().ok().filter(|n| n.is_finite())?;
    Some(n.clamp(0.0, most(key)).round())
}

/// A switch as written: `1` / `on` / `true` or `0` / `off` / `false`.
pub fn parse_switch(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// A percentage as the file keeps it.
pub fn text(n: f32) -> String {
    format!("{:.0}", n.round())
}

/// The `controls.ini` key of a switch.
pub fn key_of(source: Source) -> &'static str {
    SOURCES.iter().find(|(s, _)| *s == source).map_or("", |(_, k)| k)
}

/// The switch a `controls.ini` key names.
pub fn source_of(key: &str) -> Option<Source> {
    SOURCES.iter().find(|(_, k)| *k == key).map(|(s, _)| *s)
}

/// The grip motors' strength now (percent).
pub fn strength() -> f32 {
    f32::from_bits(STRENGTH.load(Ordering::Relaxed))
}

/// The trigger motors' strength now (percent).
pub fn trigger_strength() -> f32 {
    f32::from_bits(TRIGGER.load(Ordering::Relaxed))
}

/// Whether `source` may make the pads vibrate now.
pub fn on(source: Source) -> bool {
    ON.load(Ordering::Relaxed) & (1 << source as u8) != 0
}

/// Whether an Xbox pad's triggers are to shake softly ([`crate::impulse`]). Only for whoever wants it: without it they are as strong as in 0.7.1.
pub fn gentle() -> bool {
    GENTLE.load(Ordering::Relaxed)
}

/// Sets [`gentle`] now.
pub fn set_gentle(on: bool) {
    GENTLE.store(on, Ordering::Relaxed);
}

/// Sets one strength now (`key` is [`STRENGTH_KEY`] or [`TRIGGER_KEY`]).
pub fn set_strength(key: &str, percent: f32) {
    let at = if key == TRIGGER_KEY { &TRIGGER } else { &STRENGTH };
    at.store(percent.clamp(0.0, most(key)).to_bits(), Ordering::Relaxed);
}

/// Sets one switch now.
pub fn set_on(source: Source, on: bool) {
    let bit = 1 << source as u8;
    if on {
        ON.fetch_or(bit, Ordering::Relaxed);
    } else {
        ON.fetch_and(!bit, Ordering::Relaxed);
    }
}

/// Takes the values of `controls.ini` (`get` reads a key): an absent or bad
/// one is the default.
pub(crate) fn sync(get: impl Fn(&str) -> Option<String>) {
    set_gentle(get(GENTLE_KEY).as_deref().and_then(parse_switch) == Some(true));
    let (strength, trigger, on) = read(get);
    STRENGTH.store(strength.to_bits(), Ordering::Relaxed);
    TRIGGER.store(trigger.to_bits(), Ordering::Relaxed);
    ON.store(on, Ordering::Relaxed);
}

/// The strengths and the switches' bits the file's values (`get`) give.
fn read(get: impl Fn(&str) -> Option<String>) -> (f32, f32, u8) {
    let percent = |key: &str| get(key).and_then(|text| parse(key, &text)).unwrap_or(FULL);
    let mut on = ALL_ON;
    for (source, key) in SOURCES {
        if get(key).as_deref().and_then(parse_switch) == Some(false) {
            on &= !(1 << source as u8);
        }
    }
    (percent(STRENGTH_KEY), percent(TRIGGER_KEY), on)
}

/// A motor level (0 to 1) at `percent`: never more than a full motor.
pub(crate) fn scaled(level: f32, percent: f32) -> f32 {
    if percent == FULL {
        return level;
    }
    let level = level * (percent.max(0.0) / FULL);
    // (No `min`: that would make a full motor of what is no number.)
    if percent > FULL && level > 1.0 { 1.0 } else { level }
}

/// What the game's `SetRumble` asked for (grips low and high, triggers left
/// and right, 0 to 1) as the pads get it: silent with Game rumble off, else
/// each kind of motor at its strength.
pub(crate) fn game_levels(levels: [f32; 4]) -> [f32; 4] {
    game_levels_at(levels, on(Source::Game), strength(), trigger_strength())
}

fn game_levels_at([low, high, left, right]: [f32; 4], game: bool, grips: f32, triggers: f32) -> [f32; 4] {
    if !game {
        return [0.0; 4];
    }
    [scaled(low, grips), scaled(high, grips), scaled(left, triggers), scaled(right, triggers)]
}

/// The gain on a DualSense's haptic sounds: none with Game rumble off, else
/// the grips' strength. Full at most: these are sounds, which would clip.
pub(crate) fn haptics_scale() -> f32 {
    if on(Source::Game) { scaled(1.0, strength().min(FULL)) } else { 0.0 }
}

/// A trigger level of the vehicle's feedback (0 to 1) as the trigger motor
/// gets it. (The feedback alone, without the grips: Game rumble off.)
pub(crate) fn vehicle_trigger(level: f32) -> f32 {
    if strength() <= 0.0 { 0.0 } else { scaled(level, trigger_strength()) }
}

#[cfg(test)]
pub(crate) fn reset_for_test() {
    sync(|_| None);
}

/// The tests that change the live values hold this, as they share them.
#[cfg(test)]
pub(crate) static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strengths_parse_as_whole_percents_from_0_to_their_most() {
        let parse = |text| parse(TRIGGER_KEY, text);
        let grips = |text| super::parse(STRENGTH_KEY, text);
        assert_eq!((grips("150"), grips("200%"), grips("999")), (Some(150.0), Some(MOST), Some(MOST)));
        assert_eq!((grips("-5"), grips("inf"), grips("NaN")), (Some(0.0), None, None));
        assert_eq!(parse("60"), Some(60.0));
        assert_eq!(parse(" 75% "), Some(75.0));
        assert_eq!(parse("62.4"), Some(62.0));
        assert_eq!(parse("0"), Some(0.0));
        assert_eq!(parse("-5"), Some(0.0));
        assert_eq!(parse("250"), Some(FULL));
        assert_eq!(parse("loud"), None);
        assert_eq!(parse("NaN"), None);
        assert_eq!(text(60.0), "60");
        assert_eq!(text(0.0), "0");
    }

    #[test]
    fn switches_parse_the_usual_spellings() {
        assert_eq!(parse_switch("0"), Some(false));
        assert_eq!(parse_switch(" Off "), Some(false));
        assert_eq!(parse_switch("1"), Some(true));
        assert_eq!(parse_switch("on"), Some(true));
        assert_eq!(parse_switch("maybe"), None);
    }

    #[test]
    fn full_strength_leaves_a_level_alone_and_less_scales_it() {
        assert_eq!(scaled(0.7, FULL), 0.7);
        assert_eq!(scaled(1.0, 0.0), 0.0);
        assert!((scaled(1.0, 40.0) - 0.4).abs() < 1e-6);
        assert!((scaled(0.5, 50.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn more_than_full_helps_weak_signals_and_never_passes_a_full_motor() {
        assert!((scaled(0.3, MOST) - 0.6).abs() < 1e-6);
        assert_eq!((scaled(0.5, MOST), scaled(0.8, MOST), scaled(1.0, 105.0), scaled(0.0, MOST)), (1.0, 1.0, 1.0, 0.0));
        assert!(scaled(f32::NAN, MOST).is_nan(), "what is no number is no full motor");
        for percent in 100..=200 {
            for level in 0..=100 {
                let (was, now) = (level as f32 / 100.0, scaled(level as f32 / 100.0, percent as f32));
                assert!((was..=1.0).contains(&now), "{was} at {percent}% is {now}");
            }
        }
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_for_test();
        set_strength(STRENGTH_KEY, 1e9);
        set_strength(TRIGGER_KEY, 1e9);
        assert_eq!((strength(), trigger_strength()), (MOST, FULL));
        let [low, high, left, right] = game_levels([0.25, 0.75, 0.4, 0.9]);
        assert_eq!([low, high, left, right], [0.5, 1.0, 0.4, 0.9], "only the grips");
        assert_eq!(haptics_scale(), 1.0, "a DualSense's sounds would clip");
        assert_eq!(vehicle_trigger(0.5), 0.5);
        set_on(Source::Game, false);
        assert_eq!((game_levels([1.0; 4]), haptics_scale()), ([0.0; 4], 0.0));
        reset_for_test();
    }

    #[test]
    fn the_game_levels_scale_each_kind_of_motor_by_its_own_strength() {
        let asked = [1.0, 0.5, 0.8, 0.2];
        assert_eq!(game_levels_at(asked, true, FULL, FULL), asked, "defaults: as before");
        let [low, high, left, right] = game_levels_at(asked, true, 50.0, 25.0);
        assert!((low - 0.5).abs() < 1e-6 && (high - 0.25).abs() < 1e-6, "grips at 50%");
        assert!((left - 0.2).abs() < 1e-6 && (right - 0.05).abs() < 1e-6, "triggers at 25%");
        assert_eq!(game_levels_at(asked, true, 0.0, FULL)[..2], [0.0, 0.0], "grips off, triggers kept");
        assert_eq!(game_levels_at(asked, true, 0.0, FULL)[2..], [0.8, 0.2]);
        assert_eq!(game_levels_at(asked, false, FULL, FULL), [0.0; 4], "game rumble off");
    }

    #[test]
    fn the_file_sets_the_values_and_a_bad_one_is_the_default() {
        let file = |k: &str| match k {
            STRENGTH_KEY => Some("40".to_owned()),
            TRIGGER_KEY => Some("strong".to_owned()),
            "vibration_shifts" => Some("0".to_owned()),
            "vibration_crashes" => Some("off".to_owned()),
            "vibration_game" => Some("what".to_owned()),
            _ => None,
        };
        let (strength, trigger, on) = read(file);
        assert_eq!((strength, trigger), (40.0, FULL));
        assert_eq!(on, ALL_ON & !(1 << Source::Shifts as u8) & !(1 << Source::Crashes as u8));
        assert_eq!(read(|_| None), (FULL, FULL, ALL_ON));
    }

    #[test]
    fn soft_triggers_come_from_the_file_and_only_when_asked_for() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (said, is) in [(Some("1"), true), (Some("on"), true), (Some("0"), false), (Some("what"), false), (None, false)] {
            set_gentle(!is);
            sync(|key| said.filter(|_| key == GENTLE_KEY).map(str::to_owned));
            assert_eq!(gentle(), is, "{said:?}");
            assert_eq!((strength(), trigger_strength()), (FULL, FULL), "a file without the strengths");
        }
        reset_for_test();
    }

    #[test]
    fn every_switch_has_a_key_and_its_own_bit() {
        let mut bits = 0u8;
        for (source, key) in SOURCES {
            assert_eq!(key_of(source), key);
            assert_eq!(source_of(key), Some(source));
            assert!(key.starts_with("vibration_"));
            assert_eq!(bits & (1 << source as u8), 0, "{key}: shared bit");
            bits |= 1 << source as u8;
        }
        assert_eq!(bits, ALL_ON);
        assert_eq!(source_of(STRENGTH_KEY), None);
    }

    #[test]
    fn live_switches_and_strengths_reach_the_game_and_vehicle_levels() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        reset_for_test();
        assert_eq!(game_levels([1.0; 4]), [1.0; 4]);
        assert_eq!(haptics_scale(), 1.0);
        set_strength(STRENGTH_KEY, 30.0);
        set_strength(TRIGGER_KEY, 60.0);
        let got = game_levels([1.0; 4]);
        assert!((got[0] - 0.3).abs() < 1e-6 && (got[3] - 0.6).abs() < 1e-6, "{got:?}");
        assert!((haptics_scale() - 0.3).abs() < 1e-6);
        assert!((vehicle_trigger(0.5) - 0.3).abs() < 1e-6);
        set_on(Source::Game, false);
        assert!(!on(Source::Game) && on(Source::Braking));
        assert_eq!(game_levels([1.0; 4]), [0.0; 4]);
        assert_eq!(haptics_scale(), 0.0);
        assert!((vehicle_trigger(0.5) - 0.3).abs() < 1e-6, "vehicle feedback is not the game's");
        set_on(Source::Game, true);
        assert!(on(Source::Game));
        set_strength(STRENGTH_KEY, 0.0);
        assert_eq!(vehicle_trigger(1.0), 0.0, "no vibration at all");
        set_strength(STRENGTH_KEY, 10.0);
        assert!((vehicle_trigger(0.5) - 0.3).abs() < 1e-6, "weak grips leave the triggers alone");
        reset_for_test();
    }
}
