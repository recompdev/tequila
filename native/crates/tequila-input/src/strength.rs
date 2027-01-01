//! How hard the keys and mouse buttons bound to the triggers press them, in percent: Darner's setting, in its words. (Its `gameinput/strength.rs`,
//! GPL-3.0-or-later.) A pad's own triggers are left as they are. Read from Darner's `controls.ini` at the start; who changes one writes it down.

use std::sync::{Mutex, OnceLock, PoisonError};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

/// A full press: today's behaviour.
pub const FULL: f32 = 100.0;
/// The least a strength can be: a key that presses nothing would be unbound.
pub const LEAST: f32 = 1.0;
/// The step when the file names none.
pub const DEFAULT_STEP: f32 = 5.0;

/// The `controls.ini` keys.
pub const LT_KEY: &str = "lt_strength";
pub const RT_KEY: &str = "rt_strength";
pub const STEP_KEY: &str = "strength_step";

/// The strengths and the step now, as `f32` bits of a percentage.
static LT: AtomicU32 = AtomicU32::new(0x42C8_0000); // 100.0
static RT: AtomicU32 = AtomicU32::new(0x42C8_0000);
static STEP: AtomicU32 = AtomicU32::new(0x40A0_0000); // 5.0

/// A strength as written (`60`, `60%`, `62.5 %`): clamped to [`LEAST`]..=[`FULL`];
/// none when it is not a number.
pub fn parse(text: &str) -> Option<f32> {
    let n = text.trim().trim_end_matches('%').trim().parse::<f32>().ok().filter(|n| n.is_finite())?;
    Some(round(n.clamp(LEAST, FULL)))
}

/// A step as written: 0.5 to 50 percent; none otherwise.
pub fn parse_step(text: &str) -> Option<f32> {
    let n = text.trim().trim_end_matches('%').trim().parse::<f32>().ok().filter(|n| n.is_finite())?;
    (0.5..=50.0).contains(&n).then(|| round(n))
}

/// To a tenth of a percent, so steps of 12.5 do not drift.
fn round(n: f32) -> f32 {
    (n * 10.0).round() / 10.0
}

/// A percentage as the file keeps it: `60`, `62.5`.
pub fn text(n: f32) -> String {
    let n = round(n);
    if n.fract() == 0.0 { format!("{n:.0}") } else { format!("{n}") }
}

/// A percentage as shown: `60%`, `62.5%`.
pub fn shown(n: f32) -> String {
    format!("{}%", text(n))
}

fn load(at: &AtomicU32) -> f32 {
    f32::from_bits(at.load(Ordering::Relaxed))
}

/// LT's strength now (percent).
pub fn lt() -> f32 {
    load(&LT)
}

/// RT's strength now (percent).
pub fn rt() -> f32 {
    load(&RT)
}

/// The step now (percent).
pub fn step() -> f32 {
    load(&STEP)
}

/// Takes the values of `controls.ini` (`get` reads a key): an absent or bad one
/// is the default.
pub(crate) fn sync(get: impl Fn(&str) -> Option<String>) {
    let (lt, rt, step) = read(get);
    LT.store(lt.to_bits(), Ordering::Relaxed);
    RT.store(rt.to_bits(), Ordering::Relaxed);
    STEP.store(step.to_bits(), Ordering::Relaxed);
}

/// LT's and RT's strengths and the step the file's values (`get`) give.
fn read(get: impl Fn(&str) -> Option<String>) -> (f32, f32, f32) {
    let one = |key, parse: fn(&str) -> Option<f32>, default| get(key).as_deref().and_then(parse).unwrap_or(default);
    (one(LT_KEY, parse, FULL), one(RT_KEY, parse, FULL), one(STEP_KEY, parse_step, DEFAULT_STEP))
}

/// A trigger's value from keys (0 to 1) at `percent`.
pub(crate) fn scaled(value: f32, percent: f32) -> f32 {
    if percent >= FULL { value } else { value * (percent / FULL) }
}

/// A strength one step up or down, kept within [`LEAST`]..=[`FULL`].
pub fn stepped(now: f32, step: f32, up: bool) -> f32 {
    round(if up { now + step } else { now - step }.clamp(LEAST, FULL))
}

/// Which step key was pressed at this poll, given which are held now and which
/// were at the last (`state`): up, down, or none (both at once is none).
pub fn pressed(state: &mut u8, up_held: bool, down_held: bool) -> Option<bool> {
    let now = u8::from(up_held) | (u8::from(down_held) << 1);
    let fresh = now & !*state;
    *state = now;
    match (now, fresh) {
        (3, _) => None,
        (_, 1) => Some(true),
        (_, 2) => Some(false),
        _ => None,
    }
}

/// The step keys held at the last poll, two bits (up, down) per pair: both
/// triggers, LT alone, RT alone.
static HELD: AtomicU8 = AtomicU8::new(0);

/// Which strengths each pair of step keys moves: (LT, RT).
const PAIRS: [(bool, bool); 3] = [(true, true), (true, false), (false, true)];

/// The strengths after this poll's presses (`up_down` per pair as in [`PAIRS`], with
/// `state` the bits held at the last poll): `None` when no step key was newly pressed.
fn after(state: &mut u8, up_down: [(bool, bool); 3], lt: f32, rt: f32, step: f32) -> Option<(f32, f32)> {
    let (mut l, mut r, mut moved) = (lt, rt, false);
    let mut next = 0;
    for (i, ((up_held, down_held), (on_lt, on_rt))) in up_down.into_iter().zip(PAIRS).enumerate() {
        let mut bits = (*state >> (2 * i)) & 3;
        let up = pressed(&mut bits, up_held, down_held);
        next |= bits << (2 * i);
        let Some(up) = up else { continue };
        moved = true;
        if on_lt {
            l = stepped(l, step, up);
        }
        if on_rt {
            r = stepped(r, step, up);
        }
    }
    *state = next;
    moved.then_some((l, r))
}

/// Sets one of the three now (`key` is [`LT_KEY`], [`RT_KEY`] or [`STEP_KEY`]).
pub fn set(key: &str, percent: f32) {
    let (at, least, most) = match key {
        LT_KEY => (&LT, LEAST, FULL),
        RT_KEY => (&RT, LEAST, FULL),
        _ => (&STEP, 0.5, 50.0),
    };
    if percent.is_finite() {
        at.store(round(percent.clamp(least, most)).to_bits(), Ordering::Relaxed);
    }
}

/// The step keys, as the player's file names them: both triggers up and down, LT, RT.
const STEP_KEYS: [&str; 6] =
    ["trigger_strength_up", "trigger_strength_down", "lt_strength_up", "lt_strength_down", "rt_strength_up", "rt_strength_down"];
static BOUND: Mutex<[Vec<u8>; 6]> = Mutex::new([const { Vec::new() }; 6]);
static STEPPED: OnceLock<fn(f32, f32)> = OnceLock::new();

/// Whom to tell of a step: LT's and RT's strengths, once they are kept. (Not on the frame's thread.)
pub fn on_step(tell: fn(f32, f32)) {
    let _ = STEPPED.set(tell);
}

/// The step keys from now on: what `get` has for each of their names.
pub fn bind(get: impl Fn(&str) -> Option<String>) {
    let keys = |name: &str| get(name).map_or_else(Vec::new, |keys| keys.split(',').filter_map(crate::mnk::key).collect());
    *BOUND.lock().unwrap_or_else(PoisonError::into_inner) = STEP_KEYS.map(keys);
}

/// Once a frame that is the game's.
pub(crate) fn frame() {
    let bound = BOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if bound.iter().all(Vec::is_empty) {
        return;
    }
    // SAFETY: a plain query.
    let held = |i: usize| bound[i].iter().any(|&vk| crate::host_keys::async_key_state(vk.into()) < 0);
    let Some((lt, rt)) = poll([(held(0), held(1)), (held(2), held(3)), (held(4), held(5))]) else { return };
    tracing::info!("input: keys press the triggers with {} and {}", shown(lt), shown(rt));
    let keep = move || {
        if let Err(why) = crate::controls_ini::keep(&[(LT_KEY, &text(lt)), (RT_KEY, &text(rt))]) {
            tracing::warn!("input: the strength is not kept: {why}");
        }
        if let Some(tell) = STEPPED.get() {
            tell(lt, rt);
        }
    };
    let _ = std::thread::Builder::new().name("input: strength".into()).spawn(keep);
}

/// The poll's step: with a step key newly pressed, its strengths move by the step
/// (both triggers, or LT or RT alone); the new values are returned (LT, RT) for the
/// caller to keep and show.
pub fn poll(up_down: [(bool, bool); 3]) -> Option<(f32, f32)> {
    let mut state = HELD.load(Ordering::Relaxed);
    let now = after(&mut state, up_down, lt(), rt(), step());
    HELD.store(state, Ordering::Relaxed);
    let (lt, rt) = now?;
    LT.store(lt.to_bits(), Ordering::Relaxed);
    RT.store(rt.to_bits(), Ordering::Relaxed);
    Some((lt, rt))
}

#[test]
fn the_lt_and_rt_keys_move_one_trigger_and_the_shared_keys_both() {
    let none = (false, false);
    let mut s = 0;
    assert_eq!(after(&mut s, [none, (true, false), none], 60.0, 60.0, 5.0), Some((65.0, 60.0)));
    // Still held: no second step.
    assert_eq!(after(&mut s, [none, (true, false), none], 65.0, 60.0, 5.0), None);
    assert_eq!(after(&mut s, [none, none, (false, true)], 65.0, 60.0, 5.0), Some((65.0, 55.0)));
    assert_eq!(after(&mut s, [none, none, none], 65.0, 55.0, 5.0), None);
    assert_eq!(after(&mut s, [(true, false), none, none], 65.0, 55.0, 5.0), Some((70.0, 60.0)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strengths_parse_with_or_without_the_sign_and_are_clamped() {
        assert_eq!(parse("60"), Some(60.0));
        assert_eq!(parse(" 75% "), Some(75.0));
        assert_eq!(parse("62.5 %"), Some(62.5));
        assert_eq!(parse("0"), Some(LEAST));
        assert_eq!(parse("250"), Some(FULL));
        assert_eq!(parse("hard"), None);
        assert_eq!(parse("NaN"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse_step("12.5"), Some(12.5));
        assert_eq!(parse_step("5%"), Some(5.0));
        assert_eq!(parse_step("0"), None);
        assert_eq!(parse_step("80"), None);
    }

    #[test]
    fn percentages_are_written_without_needless_decimals() {
        assert_eq!(text(60.0), "60");
        assert_eq!(text(62.5), "62.5");
        assert_eq!(text(87.500_01), "87.5");
        assert_eq!(shown(100.0), "100%");
        assert_eq!(shown(37.5), "37.5%");
    }

    #[test]
    fn a_full_strength_leaves_the_trigger_alone_and_less_scales_it() {
        assert_eq!(scaled(1.0, FULL), 1.0);
        assert_eq!(scaled(0.0, 60.0), 0.0);
        assert!((scaled(1.0, 60.0) - 0.6).abs() < 1e-6);
        assert!((scaled(1.0, 12.5) - 0.125).abs() < 1e-6);
    }

    #[test]
    fn steps_stop_at_the_least_and_at_full_and_do_not_drift() {
        assert_eq!(stepped(100.0, 5.0, true), 100.0);
        assert_eq!(stepped(100.0, 12.5, false), 87.5);
        assert_eq!(stepped(10.0, 12.5, false), LEAST);
        assert_eq!(stepped(5.0, 5.0, false), 1.0);
        assert_eq!(stepped(1.0, 5.0, true), 6.0);
        let mut n = FULL;
        for _ in 0..7 {
            n = stepped(n, 12.5, false);
        }
        assert_eq!(n, 12.5);
        for _ in 0..7 {
            n = stepped(n, 12.5, true);
        }
        assert_eq!(n, FULL);
    }

    #[test]
    fn a_step_key_acts_once_per_press_and_both_at_once_do_nothing() {
        let mut state = 0;
        assert_eq!(pressed(&mut state, true, false), Some(true));
        assert_eq!(pressed(&mut state, true, false), None, "held: no repeat");
        assert_eq!(pressed(&mut state, false, false), None);
        assert_eq!(pressed(&mut state, false, true), Some(false));
        assert_eq!(pressed(&mut state, true, true), None, "both held");
        assert_eq!(pressed(&mut state, false, true), None);
        assert_eq!(pressed(&mut state, false, false), None);
        assert_eq!(pressed(&mut state, true, true), None, "both at once");
    }

    #[test]
    fn the_file_sets_the_values_and_a_bad_one_is_the_default() {
        let file = |k: &str| match k {
            LT_KEY => Some("60".to_owned()),
            RT_KEY => Some("loud".to_owned()),
            STEP_KEY => Some("12.5".to_owned()),
            _ => None,
        };
        assert_eq!(read(file), (60.0, FULL, 12.5));
        assert_eq!(read(|_| None), (FULL, FULL, DEFAULT_STEP));
        // A step down from there: both move, each within its bounds.
        let (lt, rt, step) = read(file);
        assert_eq!((stepped(lt, step, false), stepped(rt, step, false)), (47.5, 87.5));
    }
}
