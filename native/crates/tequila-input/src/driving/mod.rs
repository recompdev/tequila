//! What the car does, felt in L2 and R2 of a DualSense while driving: the launcher's "Better car feeling", which sets
//! `LARP_DS_CAR_FEEL=1` (`soft`: half as hard). Off unless asked for. Ported from LarpSandwich Native by MochaMishu (`hustler-input/src/driving/`, GPL-3.0-or-later), sent in by BailufanSy.
//!
//! The title hands a pad two levels for its triggers that are always zero in this build (`+0x7A45D4`), so there is no rumble of its own to pass on. What
//! it does have are the PS5's effects, which reach the pad already ([`crate::playstation`]). For a car those are, by its own code: resistance of the
//! throttle and of the brake by the weight of the car (`+0xD1BC90`), another one of the brake while it stands and while the anti-lock works, the notch of
//! the throttle ([`larp_loader::vehicle_notch`]), and a knock for each side when a wheel hits a kerb (`+0x2246A60`). What they are like stands in the
//! game's files. So nothing of that is made here again: [`model`] adds what is missing, and [`over`] lets the title's own effect go first. While one of
//! its effects shakes a trigger, or gives way like a weapon's, ours waits. While one resists, the trigger shakes at least as hard as it resisted.
//!
//! The car is read once a frame where the title looks at it for its own effects ([`car`]), and only while this is on. There is no hook of its own:
//! without the adaptive triggers (`LARP_DS_TRIGGERS=0`) there is nothing of this either.
//!
//! The idea of making it from what the car does is ImpulseTriggersVI's (okone1995) and Darner's (`impulse/mod.rs`, both GPL-3.0-or-later), for the motors
//! in an Xbox pad's triggers. Those have their own model here ([`crate::impulse`]), and nothing of this.
//!
//! `LARP_DS_CAR_FEEL_LOG=1`: what is read, what comes of it and what the title sends, twice a second, also with this off.

mod car;
mod model;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{LazyLock, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use crate::playstation::{Trigger, Triggers};
use crate::ps5_trigger;
use car::Car;
use model::{Model, Shake, Told};

/// 0 off, 1 soft, 2 strong.
static STRENGTH: AtomicU32 = AtomicU32::new(0);
/// Where the program is, once its code was compared (0: it was not, or is another).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// L2 and R2 as they are to shake, and since when: see [`packed`].
static SHAKES: AtomicU64 = AtomicU64::new(0);
/// Nobody said anything for so long: the title does not look at cars just now, and nothing shakes.
const OLD: u32 = 150;

fn logged() -> bool {
    static LOG: LazyLock<bool> = LazyLock::new(|| larp_core::switch::on("LARP_DS_CAR_FEEL_LOG"));
    *LOG
}

fn clock() -> Duration {
    static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);
    BEGAN.elapsed()
}

/// `LARP_DS_CAR_FEEL` in words: 0 off, 1 soft, 2 strong.
fn asked(word: Option<&str>) -> u32 {
    match word.map(|w| w.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes" | "strong") => 2,
        Some("soft") => 1,
        _ => 0,
    }
}

/// How strongly, from now on: 0 off, 1 soft, 2 strong.
fn set(strength: u32) {
    STRENGTH.store(strength.min(2), Relaxed);
    listen();
}

/// The title's code goes on as it is; with this on, ours looks at the car after it.
fn listen() {
    let wanted = BASE.load(Acquire) != 0 && (STRENGTH.load(Relaxed) != 0 || logged());
    larp_loader::vehicle_notch::watch(wanted.then_some(drives as larp_loader::vehicle_notch::Watcher));
}

/// Compares the title's code that this goes by. Nothing is changed.
///
/// # Safety
/// The program of our build, of `size` bytes, is mapped at `base`, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize, size: usize) {
    STRENGTH.store(asked(std::env::var("LARP_DS_CAR_FEEL").ok().as_deref()), Relaxed);
    if STRENGTH.load(Relaxed) == 0 && !logged() {
        return;
    }
    // SAFETY: inside the mapped image.
    let image = |at: usize, len: usize| (at + len <= size).then(|| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) }.to_vec());
    if let Some(why) = car::other_code(image) {
        tracing::warn!("driving on the triggers: not here: {why}");
        return;
    }
    BASE.store(base, Release);
    tracing::info!(strength = STRENGTH.load(Relaxed), "driving on the triggers: on (LARP_DS_CAR_FEEL)");
    listen();
}

struct State {
    model: Model,
    log: Log,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State { model: Model::default(), log: Log::default() }));

/// After the title's look at the triggers for the vehicle its player is in (0: none), on its thread; `theirs`: it has effects for them there, which it
/// has not for who does not drive, or flies.
fn drives(vehicle: usize, theirs: bool) {
    static ONCE: Once = Once::new();
    crate::survived(&ONCE, "driving is not felt in the triggers", || {
        let base = BASE.load(Acquire);
        let wanted = (STRENGTH.load(Relaxed) != 0 && crate::playstation::enabled()) || logged();
        // (A game that stands still would shake on.)
        if base == 0 || !wanted || !crate::vehicle::in_play(base) {
            SHAKES.store(0, Relaxed);
            return;
        }
        let began = Instant::now();
        // SAFETY: compared at install; the title has just looked at this vehicle itself, on this thread.
        let car = if theirs || logged() { unsafe { car::read(base, vehicle) } } else { None };
        let now = clock();
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let State { model, log } = &mut *state;
        let shakes = model.next(car.as_ref(), now.as_micros() as u64);
        SHAKES.store(if theirs { packed(shakes, now.as_millis() as u32) } else { 0 }, Relaxed);
        if logged() {
            log.next(vehicle, theirs, car.as_ref(), shakes, model, began.elapsed());
        }
    });
}

/// Both triggers and the time in one, so that they are always of the same moment.
fn packed([left, right]: [Shake; 2], ms: u32) -> u64 {
    u64::from(ms) << 32 | u64::from(u32::from_le_bytes([left.amplitude, left.hertz, right.amplitude, right.hertz]))
}

fn unpacked(packed: u64, ms: u32) -> [Shake; 2] {
    let [left, left_hertz, right, right_hertz] = (packed as u32).to_le_bytes();
    if ms.wrapping_sub((packed >> 32) as u32) > OLD {
        return [Shake::default(); 2];
    }
    [Shake { amplitude: left, hertz: left_hertz }, Shake { amplitude: right, hertz: right_hertz }]
}

/// The effects for the pad: the title's, and what the car does with them. For the thread that tells the pad, as often as it likes.
pub(crate) fn over(title: Triggers) -> Triggers {
    if logged() {
        heard(title);
    }
    let strength = STRENGTH.load(Relaxed);
    // (Of a panel of ours or another window nothing is felt, and the strength of the game's own menu at zero is that of this as well.)
    if strength == 0 || !crate::frame::is_the_games() || !crate::Feedback::current().enabled() {
        return title;
    }
    let [left, right] = unpacked(SHAKES.load(Relaxed), clock().as_millis() as u32).map(|s| weaker(s, strength));
    Triggers { left: with(title.left, left), right: with(title.right, right) }
}

fn weaker(shake: Shake, strength: u32) -> Shake {
    Shake { amplitude: if strength == 1 { shake.amplitude.div_ceil(2) } else { shake.amplitude }, ..shake }
}

/// How hard each tenth of the way resists, if the effect is of that kind or none.
fn resists(effect: Trigger) -> Option<[u8; 10]> {
    match effect[0] {
        0x00 | 0x05 => Some([0; 10]),
        0x21 => {
            let zones = u16::from_le_bytes([effect[1], effect[2]]);
            let forces = u32::from_le_bytes([effect[3], effect[4], effect[5], effect[6]]);
            Some(std::array::from_fn(|i| if zones >> i & 1 == 1 { (forces >> (3 * i) & 7) as u8 + 1 } else { 0 }))
        }
        _ => None,
    }
}

/// One trigger of the title's with our shaking. A pad does one of both at a time: where the title's resists, it shakes as hard as that did if ours is
/// weaker; it never gets lighter. A trigger nobody touches does not rattle: its first tenth stays out of it.
fn with(title: Trigger, shake: Shake) -> Trigger {
    match resists(title) {
        Some(mut zones) if shake.amplitude != 0 => {
            zones[1..].iter_mut().for_each(|z| *z = (*z).max(shake.amplitude));
            ps5_trigger::encode(ps5_trigger::Trigger::MultiVibration { frequency: shake.hertz, amplitudes: zones })
        }
        _ => title,
    }
}

// ---- The log ------------------------------------------------------------------------------------------------------------------------------

const SAYS: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Log {
    said: Option<Instant>,
    readings: u32,
    unread: u32,
    slowest: Duration,
    /// The hardest of each trigger since the last line.
    hardest: [Shake; 2],
}

impl Log {
    fn next(&mut self, vehicle: usize, theirs: bool, car: Option<&Car>, shakes: [Shake; 2], model: &mut Model, took: Duration) {
        if vehicle == 0 {
            *self = Self::default();
            return;
        }
        self.readings += 1;
        self.unread += u32::from(car.is_none());
        self.slowest = self.slowest.max(took);
        for (hardest, is) in self.hardest.iter_mut().zip(shakes) {
            *hardest = if is.amplitude > hardest.amplitude { is } else { *hardest };
        }
        if self.said.get_or_insert_with(Instant::now).elapsed() < SAYS {
            return;
        }
        let told = std::mem::take(&mut model.told);
        tracing::info!(target: "tequila_input::driving", "{}", self.line(theirs, car, told));
        *self = Self { said: Some(Instant::now()), ..Self::default() };
    }

    fn line(&self, theirs: bool, car: Option<&Car>, told: Told) -> String {
        let Self { readings, unread, slowest, hardest, .. } = self;
        let read = format!("{readings} readings, {unread} without a car, at most {} us each", slowest.as_micros());
        let who = if theirs { "" } else { " (the title has no effects here)" };
        let Some(car) = car else { return format!("driving: no car could be read{who}; {read}") };
        let gear = car.gear.map_or_else(|| "no gearbox".to_owned(), |[is, wanted, of]| format!("gear {is} of {of}{}", if wanted == is { String::new() } else { format!(" (to {wanted})") }));
        let wheels: Vec<_> = car
            .wheels()
            .iter()
            .map(|w| {
                let marks: String = [(w.driven, 'D'), (w.left, 'L'), (w.touches, 'T'), (w.anti_lock, 'A'), (!w.sound, '?')].iter().filter(|m| m.0).map(|m| m.1).collect();
                format!("{marks} {:.1}/{:.1} slip {:+.2} spring {:.3}", w.rolling, w.road, w.slip, w.spring)
            })
            .collect();
        let Told { springs, change, slide, spin, anti_lock, shifts, knocks, crashes } = told;
        let [left, right] = hardest.map(|s| if s.amplitude == 0 { "-".to_owned() } else { format!("{} at {} Hz", s.amplitude, s.hertz) });
        format!(
            "driving: {:.1} m/s, {gear}, wheels [{}]; since the last line: springs up to {springs:.2} m/s, speed changed by up to {change:.2} m/s in 50 ms, slip braking {slide:.2}, \
             spinning {spin:.2}, anti-lock {anti_lock}, changes of gear {shifts}, knocks {knocks}, crashes {crashes}; ours at most L2 {left}, R2 {right}{who}; {read}",
            car.forward,
            wheels.join(" | ")
        )
    }
}

/// The title's own effects, whenever one is another than before.
fn heard(title: Triggers) {
    static BEFORE: Mutex<Triggers> = Mutex::new(Triggers { left: [0; 11], right: [0; 11] });
    static SAID: AtomicU32 = AtomicU32::new(0);
    static FULL: AtomicBool = AtomicBool::new(false);
    let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
    if *before == title {
        return;
    }
    *before = title;
    if SAID.fetch_add(1, Relaxed) < 2000 {
        tracing::info!(target: "tequila_input::driving", "the title's own: L2 {}, R2 {}", named(title.left), named(title.right));
    } else if !FULL.swap(true, Relaxed) {
        tracing::info!(target: "tequila_input::driving", "the title's own: no more of them in this log");
    }
}

/// An effect in words: `resists 0002355322`, `shakes 0000000028 at 40 Hz`.
fn named(effect: Trigger) -> String {
    let zones = |mode| resists([0x21, effect[1], effect[2], effect[3], effect[4], effect[5], effect[6], 0, 0, 0, 0]).filter(|_| effect[0] == mode);
    let digits = |zones: [u8; 10]| zones.iter().map(|z| char::from(b'0' + z)).collect::<String>();
    match (effect[0], zones(0x21), zones(0x26)) {
        (0x00 | 0x05, ..) => "nothing".to_owned(),
        (_, Some(z), _) => format!("resists {}", digits(z)),
        (_, _, Some(z)) => format!("shakes {} at {} Hz", digits(z), effect[9]),
        _ => format!("{effect:02x?}"),
    }
}
