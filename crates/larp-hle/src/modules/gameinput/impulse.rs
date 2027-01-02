//! The motors an Xbox One or Series pad has in its triggers, which XInput cannot turn: feedback made from the player's vehicle. (Darner's
//! `impulse.rs`, GPL-3.0-or-later; the model is ImpulseTriggersVI's by okone1995, GPL-3.0-or-later.) The game itself asks for nothing here: this
//! build's code sets its two trigger levels to zero before it hands them on.
//!
//! - left: a light hum while braking, and pulses when the wheels slip or lock under the brakes;
//! - right: wheelspin, sliding sideways, a pulse at each upshift (guessed from the speed), the shake of a damaged engine;
//! - both: a short pulse on impacts and landings.
//!
//! The native version's `tequila_input::impulse`, for Classic. The four motors go out through Windows.Gaming.Input at most every 20 ms while
//! exactly one Xbox pad is there; otherwise the grips stay with whoever reads the pads ([`super::Hub::rumble`]). Bluetooth pads may not show
//! Windows their trigger motors. What the vehicle does is read on the game's script thread ([`install`]).
//!
//! The mod Impulse VI has the triggers to itself when it is loaded ([`left_to_mod`]).
//!
//! `LARP_IMPULSE_TRIGGERS=0`: off. `LARP_IMPULSE_WHEELS=0`: slip guessed from the body's speed. `LARP_IMPULSE_GAIN` (0 to 2, 1): how strong.
//! `LARP_IMPULSE_TEST=1`: the motors one after the other, over and over. `LARP_IMPULSE_COMFORT=1`: strong levels are held back, the
//! quick pulses are slower and the faintest hum rests ([`felt`], [`Config::gentle`]); without it all go to the triggers as the model has them.
//! Xbox impulse trigger tuning and vibration scheduling adapted from Ememas07/tequila (GPL-3.0-or-later).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Gaming::Input::{Gamepad, GamepadVibration};

use super::feedback::{self, Feedback, Motors};
use crate::scripthook::{self, Native};

mod wheels;

/// The output period (50 Hz) and how often the pad is looked for.
const OUTPUT: Duration = Duration::from_millis(20);
const KEEPALIVE: Duration = Duration::from_millis(250);
const CHANGE_EPS: f64 = 0.005;
/// A trigger hears only of a change that a finger can tell: every new level begins its motor's drive anew.
const TRIGGER_EPS: f64 = 0.02;
/// A trigger's motor begins at this level, and rests again below the second: a weaker one whines without a shake to be felt.
const TURNS: f32 = 0.06;
const RESTS: f32 = 0.05;
/// Up to here a trigger's level is as the model has it. What is above comes ever closer to the second and never over it.
const KNEE: f32 = 0.25;
const CEILING: f32 = 0.45;
const LOOK_FOR_PAD: Duration = Duration::from_secs(2);
/// The vehicle's levels end when none came for so long: the game's scripts stand still.
const STALE_MS: u64 = 250;
/// Readings closer than this are one: the game runs its scripts in several parts a frame.
const APART_MS: u64 = 8;

/// An Xbox pad's four motors are ours.
static DRIVING: AtomicBool = AtomicBool::new(false);
/// The host was told to let that pad's grips rest ([`handover`]): only then do we turn them.
static HOST_RESTS: AtomicBool = AtomicBool::new(false);
/// The only pad is an Xbox one in the first place, and the game's motors go to it.
static ALONE: AtomicBool = AtomicBool::new(false);
/// The triggers as the game gets them, `f32` bits.
static THROTTLE: AtomicU32 = AtomicU32::new(0);
static BRAKE: AtomicU32 = AtomicU32::new(0);
static OVER: AtomicBool = AtomicBool::new(false);
/// The vehicle's trigger levels, `f32` bits, and when they came.
static VEHICLE_LT: AtomicU32 = AtomicU32::new(0);
static VEHICLE_RT: AtomicU32 = AtomicU32::new(0);
static VEHICLE_AT: AtomicU64 = AtomicU64::new(0);
/// The grips' motors as the pads are told of them.
static GRIP: Mutex<Motors> = Mutex::new(Motors(0));
/// The model's state and the wheels'.
static MODEL: Mutex<(Engine, wheels::Detector)> = Mutex::new((Engine::NEW, wheels::Detector::NEW));
static READ_AT: AtomicU64 = AtomicU64::new(0);

fn asked(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| asked("LARP_IMPULSE_TRIGGERS").is_none_or(|v| v != "0"));
    *ON
}

/// Whether the mod Impulse VI (Kertadz) is loaded, by the name it is shipped under. It turns the trigger motors itself, through SDL.
fn mod_loaded() -> bool {
    // SAFETY: asks for a loaded module by its name and changes nothing.
    !unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(windows_sys::w!("impulse_vi.asi")) }.is_null()
}

/// Whether the triggers are that mod's. Asked once, when the first pad for them is there: the mods are loaded by then.
fn left_to_mod() -> bool {
    static MODS: LazyLock<bool> = LazyLock::new(|| {
        let there = mod_loaded();
        if there {
            tracing::info!("impulse triggers: left to the mod Impulse VI (impulse_vi.asi)");
        }
        there
    });
    *MODS
}

fn test_mode() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| asked("LARP_IMPULSE_TEST").is_some_and(|v| v == "1"));
    *ON
}

fn by_wheels() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| asked("LARP_IMPULSE_WHEELS").is_none_or(|v| v != "0"));
    *ON
}

fn comfort() -> bool {
    static ON: LazyLock<bool> = LazyLock::new(|| comfort_asked(asked("LARP_IMPULSE_COMFORT").as_deref()));
    *ON
}

/// Only for whoever wants it: by default the triggers are as strong as in 0.7.1.
fn comfort_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| ["1", "on", "true", "yes"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)))
}

fn gain() -> f32 {
    static GAIN: LazyLock<f32> = LazyLock::new(|| {
        asked("LARP_IMPULSE_GAIN").and_then(|v| v.parse::<f32>().ok()).filter(|g| g.is_finite()).map_or(1.0, |g| g.clamp(0.0, 2.0))
    });
    *GAIN
}

fn now_ms() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64
}

fn load(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Ordering::Relaxed))
}

/// The pads now: whether an Xbox pad in the first place is `alone` and the game's motors go to it, and the two triggers as the game gets them.
pub(super) fn pads(alone: bool, throttle: f32, brake: f32) {
    ALONE.store(alone, Ordering::Release);
    THROTTLE.store(throttle.to_bits(), Ordering::Relaxed);
    BRAKE.store(brake.to_bits(), Ordering::Relaxed);
}

/// The grips of the pad in the first place as asked for; whether they are turned here. On the rumble thread, as [`handover`].
pub(super) fn grip(motors: Motors) -> bool {
    *GRIP.lock().unwrap_or_else(PoisonError::into_inner) = motors;
    HOST_RESTS.load(Ordering::Acquire)
}

/// What the host is to tell the pad in the first place, once each time its motors change hands: to rest when they become ours, and what the grips
/// were last asked for when they are the host's again.
pub(super) fn handover() -> Option<Motors> {
    let ours = DRIVING.load(Ordering::Acquire);
    if ours == HOST_RESTS.load(Ordering::Acquire) || OVER.load(Ordering::Acquire) {
        return None;
    }
    Some(if ours { Motors(0) } else { *GRIP.lock().unwrap_or_else(PoisonError::into_inner) })
}

/// The host was told what [`handover`] gave.
pub(super) fn handed_over() {
    HOST_RESTS.store(!HOST_RESTS.load(Ordering::Acquire), Ordering::Release);
}

/// What the game's script functions say of the vehicle the player is in.
#[derive(Clone, Copy, Debug, Default)]
struct Vehicle {
    airborne: bool,
    /// m/s.
    speed: f32,
    /// Speed in the vehicle's frame: right, forward, up (m/s).
    local: [f32; 3],
    /// 0 to 1.
    engine_health: f32,
}

/// Whether [`vehicle`] wants to be told now: only while there is a pad for it, and not again for the same moment.
fn wants_vehicle() -> bool {
    if !DRIVING.load(Ordering::Acquire) || test_mode() {
        return false;
    }
    let (now, last) = (now_ms(), READ_AT.load(Ordering::Relaxed));
    now >= last + APART_MS && READ_AT.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// The vehicle now, `None` on foot, after each of the game's script updates that [`wants_vehicle`] wants.
///
/// # Safety
/// On the game's script thread, after its update; `base` is where the program of our build is mapped.
unsafe fn vehicle(base: usize, now: Option<Vehicle>) {
    // Darner aaf197f7 (GPL-3.0-or-later). The scripts go on behind the map, where the left trigger zooms: nothing is felt of the vehicle there. The
    // model stays as it is, as in the pause menu, where the scripts rest.
    // SAFETY: the caller's promise.
    if unsafe { crate::mouselook::paused(base) } {
        rest(now_ms());
        return;
    }
    let (throttle, brake) = (load(&THROTTLE), load(&BRAKE));
    let mut model = MODEL.lock().unwrap_or_else(PoisonError::into_inner);
    let now_ms = now_ms();
    let sample = now.map_or_else(Sample::default, |v| Sample {
        valid: true,
        airborne: v.airborne,
        speed: v.speed,
        local: v.local,
        engine_health: v.engine_health,
        throttle,
        brake,
        now_ms,
        // SAFETY: the caller's promise.
        slip: if by_wheels() { unsafe { model.1.read(base, throttle, brake, now_ms) } } else { None },
    });
    let (lt, rt) = model.0.update(&sample, &Config::with_gain(gain()).gentle(comfort()));
    VEHICLE_LT.store(lt.to_bits(), Ordering::Relaxed);
    VEHICLE_RT.store(rt.to_bits(), Ordering::Relaxed);
    VEHICLE_AT.store(now_ms, Ordering::Relaxed);
}

/// Tells the DualSense's Enhanced trigger style how the wheels slip under the brakes, after the game's script update.
///
/// # Safety
/// As [`vehicle`]'s.
unsafe fn for_trigger_style(base: usize) {
    static WHEELS: Mutex<wheels::Detector> = Mutex::new(wheels::Detector::NEW);
    static AT: AtomicU64 = AtomicU64::new(0);
    let now = now_ms();
    // SAFETY: the caller's promise.
    if now < AT.load(Ordering::Relaxed) + APART_MS {
        return;
    }
    AT.store(now, Ordering::Relaxed);
    larp_triggers::felt(super::playstation::dualsense_transport().is_some() || super::haptics::streams());
    // SAFETY: the caller's promise.
    if !larp_triggers::wants_wheels() || unsafe { crate::mouselook::paused(base) } {
        return;
    }
    let (throttle, brake) = (load(&THROTTLE), load(&BRAKE));
    // SAFETY: the caller's promise.
    let slip = unsafe { WHEELS.lock().unwrap_or_else(PoisonError::into_inner).read(base, throttle, brake, now) };
    larp_triggers::wheels(slip.map_or(0.0, |slip| slip.brake), brake);
    larp_triggers::road::rolls(slip.map_or([None; 2], |slip| slip.rolls));
}

/// Nothing of the vehicle in the triggers from `now` on.
fn rest(now: u64) {
    VEHICLE_LT.store(0, Ordering::Relaxed);
    VEHICLE_RT.store(0, Ordering::Relaxed);
    VEHICLE_AT.store(now, Ordering::Relaxed);
}

/// Whether the only pad is one whose motors are for us to turn.
fn wants_pad() -> bool {
    ALONE.load(Ordering::Acquire) && !left_to_mod()
}

/// The one Xbox pad there is: ours in the first place, and the only one of Windows.Gaming.Input's (the same, then).
fn find_pad() -> Option<Gamepad> {
    if !wants_pad() {
        return None;
    }
    let pads = Gamepad::Gamepads().ok()?;
    if pads.Size().ok()? != 1 {
        return None;
    }
    pads.GetAt(0).ok()
}

/// Begins to look for such a pad.
pub(super) fn start() {
    if !enabled() {
        tracing::info!("impulse triggers: off (LARP_IMPULSE_TRIGGERS=0)");
        return;
    }
    if let Err(why) = std::thread::Builder::new().name("gameinput: impulse triggers".into()).spawn(output) {
        tracing::warn!(%why, "impulse triggers: off");
    }
}

const PLAYER_PED_ID: Native = Native { rva: 0x450_4480, hash: 0x6471_f11f_f69d_8a77 };
const GET_VEHICLE_PED_IS_IN: Native = Native { rva: 0x4bf_5050, hash: 0xe5d1_5782_9f6b_52fe };
const GET_ENTITY_SPEED: Native = Native { rva: 0x3c0_a900, hash: 0x5acc_207e_0494_5aef };
const GET_ENTITY_SPEED_VECTOR: Native = Native { rva: 0x3c0_a880, hash: 0x95be_623a_0d24_f67e };
const IS_ENTITY_IN_AIR: Native = Native { rva: 0x3c0_ded0, hash: 0xb68d_ff49_7791_c813 };
const GET_VEHICLE_ENGINE_HEALTH: Native = Native { rva: 0x4a8_65d0, hash: 0xbc4d_df7e_6f24_0053 };

const NATIVES: [Native; 6] =
    [PLAYER_PED_ID, GET_VEHICLE_PED_IS_IN, GET_ENTITY_SPEED, GET_ENTITY_SPEED_VECTOR, IS_ENTITY_IN_AIR, GET_VEHICLE_ENGINE_HEALTH];

/// The script functions that tell of hits and doors ([`larp_triggers::knocks`]).
const KNOCKS: [Native; larp_triggers::knocks::NATIVES.len()] = {
    let mut all = [Native { rva: 0, hash: 0 }; larp_triggers::knocks::NATIVES.len()];
    let mut n = 0;
    while n < all.len() {
        (all[n].rva, all[n].hash) = larp_triggers::knocks::NATIVES[n];
        n += 1;
    }
    all
};

/// Has the vehicle read after each of the game's script updates, in build 1.0.2.1.
///
/// # Safety
/// `base` is the mapped title image, and no title thread runs yet.
pub(super) unsafe fn install(blake3_hex: &str, base: usize) {
    let style = larp_triggers::asked();
    if !style && (!enabled() || mod_loaded()) {
        return;
    }
    // SAFETY: the caller's promise.
    unsafe { scripthook::install(blake3_hex, base, turn) };
    if !scripthook::check(&NATIVES) {
        tracing::warn!("impulse triggers: the script update is not hooked or a script function is not where it should be; no feedback of the vehicle");
        return;
    }
    larp_triggers::knocks::known(larp_triggers::knocks::on() && scripthook::check(&KNOCKS));
    tracing::info!("impulse triggers: the vehicle is read after each script update");
}

fn turn() {
    // SAFETY: on the script thread, after its update.
    unsafe { for_trigger_style(scripthook::base()) };
    // SAFETY: on the script thread, after its update; it asks only if the functions were found.
    larp_triggers::knocks::turn(|what, asked| unsafe { scripthook::call(KNOCKS[what], asked) });
    if wants_vehicle() {
        // SAFETY: on the script thread, after its update; the functions were checked in `install`.
        unsafe { vehicle(scripthook::base(), read_vehicle()) };
    }
}

fn low(word: u64) -> f32 {
    f32::from_bits(word as u32)
}

/// # Safety
/// As [`turn`]'s.
unsafe fn read_vehicle() -> Option<Vehicle> {
    // SAFETY: the caller's promise; a handle of the game's is two words.
    unsafe {
        let [a, b, ..] = scripthook::call(PLAYER_PED_ID, &[]);
        if (a, b) == (0, 0) {
            return None;
        }
        let [a, b, ..] = scripthook::call(GET_VEHICLE_PED_IS_IN, &[a, b, 0]);
        if (a, b) == (0, 0) {
            return None;
        }
        let health = low(scripthook::call(GET_VEHICLE_ENGINE_HEALTH, &[a, b])[0]);
        let local = scripthook::call(GET_ENTITY_SPEED_VECTOR, &[a, b, 1]);
        Some(Vehicle {
            airborne: scripthook::call(IS_ENTITY_IN_AIR, &[a, b])[0] & 0xff != 0,
            speed: low(scripthook::call(GET_ENTITY_SPEED, &[a, b])[0]),
            local: [low(local[0]), low(local[0] >> 32), low(local[1])],
            // The game counts to 1000; 1 or below is taken as 0 to 1.
            engine_health: if health > 1.0 { health / 1000.0 } else { health },
        })
    }
}

fn should_send(last: Option<(GamepadVibration, Instant)>, next: GamepadVibration, now: Instant, trigger_eps: f64) -> bool {
    let Some((prev, sent_at)) = last else {
        return true;
    };
    let pairs = [
        (prev.LeftMotor, next.LeftMotor, CHANGE_EPS),
        (prev.RightMotor, next.RightMotor, CHANGE_EPS),
        (prev.LeftTrigger, next.LeftTrigger, trigger_eps),
        (prev.RightTrigger, next.RightTrigger, trigger_eps),
    ];
    let changed = pairs
        .iter()
        .any(|&(a, b, eps)| (a == 0.0) != (b == 0.0) || (a - b).abs() > eps);
    if changed {
        return true;
    }
    let any_nonzero = pairs.iter().any(|&(_, b, _)| b > 0.0);
    any_nonzero && now.saturating_duration_since(sent_at) >= KEEPALIVE
}

fn output() {
    let mut pad: Option<Gamepad> = None;
    let mut looked: Option<Instant> = None;
    let mut last_sent: Option<(GamepadVibration, Instant)> = None;
    while !OVER.load(Ordering::Acquire) {
        std::thread::sleep(if pad.is_some() { OUTPUT } else { LOOK_FOR_PAD / 4 });
        if looked.is_none_or(|at| at.elapsed() >= LOOK_FOR_PAD) {
            looked = Some(Instant::now());
            let found = find_pad();
            match (&pad, &found) {
                (None, Some(_)) => {
                    last_sent = None;
                    tracing::info!("impulse triggers: an Xbox pad's trigger motors are ours (Windows.Gaming.Input)");
                }
                (Some(old), Some(new)) if old != new => {
                    let _ = old.SetVibration(GamepadVibration::default());
                    last_sent = None;
                }
                (Some(old), None) => {
                    let _ = old.SetVibration(GamepadVibration::default());
                    last_sent = None;
                    tracing::info!("impulse triggers: no single Xbox pad any more");
                }
                _ => {}
            }
            pad = found;
            DRIVING.store(pad.is_some(), Ordering::Release);
        }
        // The rumble thread first stops what the host holds, so that the two never fight over the grips.
        if let Some(current) = pad.as_ref().filter(|_| HOST_RESTS.load(Ordering::Acquire)) {
            let turning = last_sent.map_or([false; 2], |(told, _)| [told.LeftTrigger > 0.0, told.RightTrigger > 0.0]);
            let next = levels(now_ms(), super::pads_are_the_games(), turning);
            let now = Instant::now();
            if should_send(last_sent, next, now, if comfort() { TRIGGER_EPS } else { CHANGE_EPS }) {
                match current.SetVibration(next) {
                    Ok(()) => last_sent = Some((next, now)),
                    Err(why) => {
                        tracing::warn!(%why, "impulse triggers: vibration failed, returning control to the host");
                        last_sent = None;
                        DRIVING.store(false, Ordering::Release);
                        // Reacquire on the next probe, including a fresh SDL stop.
                        looked = Some(now);
                        pad = None;
                    }
                }
            }
        }
    }
    // The end: this thread told the pad last, so it says the last word.
    if let Some(pad) = pad {
        let _ = pad.SetVibration(GamepadVibration::default());
    }
    DRIVING.store(false, Ordering::Release);
}

/// A trigger's level as its motor gets it from the model's: by the game's Vibration & Haptics Strength (0..=10), as it is
/// now. The motor is best felt at a low level; near its full one it stings the finger and whines. (Its last level said whether it is `turning`.)
fn felt(level: f32, turning: bool, comfort: bool) -> f32 {
    let level = if comfort && level > KNEE { CEILING - (CEILING - KNEE) * (-(level - KNEE) / (CEILING - KNEE)).exp() } else { level };
    let level = level * feedback::scale();
    if comfort && level < if turning { RESTS } else { TURNS } { 0.0 } else { level }
}

/// The motors now. The triggers rest while the input is not the `games`: another window is in front, or something of ours has it.
fn levels(now: u64, games: bool, turning: [bool; 2]) -> GamepadVibration {
    let (low, high, lt, rt) = if test_mode() {
        test_levels(now)
    } else {
        let (low, high) = GRIP.lock().unwrap_or_else(PoisonError::into_inner).speeds();
        let heard = games && Feedback::current().enabled() && now.saturating_sub(VEHICLE_AT.load(Ordering::Relaxed)) < STALE_MS;
        let of = |level, turning| if heard { felt(load(level), turning, comfort()) } else { 0.0 };
        let (lt, rt) = (of(&VEHICLE_LT, turning[0]), of(&VEHICLE_RT, turning[1]));
        (f32::from(low) / 65535.0, f32::from(high) / 65535.0, lt, rt)
    };
    let [low, high, lt, rt] = [low, high, lt, rt].map(|level| f64::from(level.clamp(0.0, 1.0)));
    GamepadVibration { LeftMotor: low, RightMotor: high, LeftTrigger: lt, RightTrigger: rt }
}

/// The pad's four motors off, for good; waits a quarter of a second at most.
pub(super) fn stop() {
    OVER.store(true, Ordering::Release);
    let until = Instant::now() + Duration::from_millis(250);
    while DRIVING.load(Ordering::Acquire) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// `LARP_IMPULSE_TEST=1`: grips low and high and triggers left and right, twelve seconds round.
fn test_levels(now: u64) -> (f32, f32, f32, f32) {
    match now % 12_000 {
        0..2_000 => (0.0, 0.0, 1.0, 0.0),
        2_000..4_000 => (0.0, 0.0, 0.0, 1.0),
        4_000..6_000 => (0.0, 0.0, 1.0, 1.0),
        6_000..8_000 => (0.5, 0.5, 0.0, 0.0),
        8_000..10_000 => (1.0, 1.0, 1.0, 1.0),
        _ => (0.0, 0.0, 0.0, 0.0),
    }
}

/// One reading of the player's vehicle.
#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    /// The player is in a vehicle.
    valid: bool,
    airborne: bool,
    /// m/s.
    speed: f32,
    /// Speed in the vehicle's frame: right, forward, up (m/s).
    local: [f32; 3],
    /// 0 to 1.
    engine_health: f32,
    throttle: f32,
    brake: f32,
    now_ms: u64,
    /// The wheels' own slip; none: go by the body.
    slip: Option<wheels::Slip>,
}

/// The feedback's tuning (the defaults of the model this is ported from).
#[derive(Clone, Copy, Debug)]
struct Config {
    gain: f32,
    brake_gain: f32,
    abs_freq_hz: f32,
    abs_min_brake: f32,
    abs_gain: f32,
    abs_min_decel: f32,
    abs_min_slip_deg: f32,
    launch_min_throttle: f32,
    launch_gain: f32,
    launch_min_speed: f32,
    launch_max_speed: f32,
    drift_min_angle: f32,
    drift_gain: f32,
    drift_min_speed: f32,
    wheel_drive_gain: f32,
    wheel_side_gain: f32,
    wheel_abs_gain: f32,
    shift_gain: f32,
    damage_gain: f32,
    damage_freq_hz: f32,
    impact_gain: f32,
    landing_gain: f32,
    motor_floor: f32,
    max_trigger: f32,
}

impl Config {
    fn with_gain(gain: f32) -> Self {
        Self {
            gain,
            brake_gain: 0.14,
            abs_freq_hz: 15.0,
            abs_min_brake: 0.55,
            abs_gain: 0.25,
            abs_min_decel: 3.0,
            abs_min_slip_deg: 6.0,
            launch_min_throttle: 0.75,
            launch_gain: 0.45,
            launch_min_speed: 1.0,
            launch_max_speed: 22.0,
            drift_min_angle: 8.0,
            drift_gain: 0.55,
            // About 29 km/h: below it a slow vehicle that steers by its rear
            // wheels (a forklift) slides sideways at its centre in every turn.
            drift_min_speed: 8.0,
            wheel_drive_gain: 0.55,
            wheel_side_gain: 0.35,
            wheel_abs_gain: 0.35,
            shift_gain: 0.28,
            damage_gain: 0.22,
            damage_freq_hz: 9.0,
            impact_gain: 0.60,
            landing_gain: 0.55,
            motor_floor: 0.08,
            max_trigger: 1.0,
        }
    }

    /// The pulses slow enough for the output: at 50 Hz a wave of 15 Hz has three levels, others each time round, and is felt as a rough buzz.
    fn gentle(mut self, on: bool) -> Self {
        if on {
            self.abs_freq_hz = 8.0;
            self.damage_freq_hz = 6.0;
        }
        self
    }
}

/// A pulse that fades linearly from `strength` to 0 over `[start, end)`.
#[derive(Clone, Copy, Debug, Default)]
struct Pulse {
    start: u64,
    end: u64,
    strength: f32,
}

impl Pulse {
    const NONE: Self = Self { start: 0, end: 0, strength: 0.0 };

    fn at(&self, now: u64) -> f32 {
        if self.end <= self.start || now >= self.end {
            return 0.0;
        }
        let t = (now.saturating_sub(self.start)) as f32 / (self.end - self.start) as f32;
        self.strength * (1.0 - t.clamp(0.0, 1.0))
    }

    fn start(now: u64, ms: u64, strength: f32) -> Self {
        Self { start: now, end: now + ms, strength }
    }
}

/// The vehicle feedback model: trigger levels from successive readings.
#[derive(Clone, Copy, Debug, Default)]
struct Engine {
    have_prev: bool,
    prev_ms: u64,
    prev_speed: f32,
    prev_forward: f32,
    prev_vertical: f32,
    a_long: f32,
    was_air: bool,
    prev_gear: u32,
    abs_phase: f32,
    damage_phase: f32,
    /// The wheels' part of each trigger, eased in and out.
    wheel_lt: f32,
    wheel_rt: f32,
    shift: Pulse,
    impact: Pulse,
    landing: Pulse,
}

/// A gear guessed from the speed (m/s), for upshift pulses.
fn gear_for_speed(speed: f32) -> u32 {
    match speed {
        s if s < 5.0 => 1,
        s if s < 12.0 => 2,
        s if s < 22.0 => 3,
        s if s < 35.0 => 4,
        _ => 5,
    }
}

const TAU: f32 = std::f32::consts::TAU;

/// How far `v` is from `onset` to `full`, 0 to 1, eased at both ends.
fn eased(v: f32, onset: f32, full: f32) -> f32 {
    let t = ((v - onset) / (full - onset)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `now` moved towards `to` over `dt` seconds, with one time constant up and one down.
fn follow(now: f32, to: f32, dt: f32, up: f32, down: f32) -> f32 {
    now + (to - now) * (1.0 - (-dt / if to > now { up } else { down }).exp())
}

impl Engine {
    const NEW: Self = Self {
        have_prev: false,
        prev_ms: 0,
        prev_speed: 0.0,
        prev_forward: 0.0,
        prev_vertical: 0.0,
        a_long: 0.0,
        was_air: false,
        prev_gear: 0,
        abs_phase: 0.0,
        damage_phase: 0.0,
        wheel_lt: 0.0,
        wheel_rt: 0.0,
        shift: Pulse::NONE,
        impact: Pulse::NONE,
        landing: Pulse::NONE,
    };

    fn reset(&mut self) {
        *self = Self::default();
    }

    /// The left and right trigger levels for this reading.
    fn update(&mut self, s: &Sample, c: &Config) -> (f32, f32) {
        if !s.valid {
            self.reset();
            return (0.0, 0.0);
        }
        let [lateral, forward, vertical] = s.local;
        if !self.have_prev {
            *self = Self {
                have_prev: true,
                prev_ms: s.now_ms,
                prev_speed: s.speed,
                prev_forward: forward,
                prev_vertical: vertical,
                was_air: s.airborne,
                prev_gear: gear_for_speed(s.speed),
                ..Self::default()
            };
            return (0.0, 0.0);
        }
        let mut dt = s.now_ms.saturating_sub(self.prev_ms) as f32 / 1000.0;
        if dt <= 0.0001 || dt > 0.15 {
            dt = 1.0 / 60.0;
        }
        self.prev_ms = s.now_ms;

        let speed = s.speed.max(0.0);
        let slip = lateral.abs().atan2(forward.abs().max(2.5)).to_degrees();
        let raw_long = (forward - self.prev_forward) / dt;
        self.a_long += (raw_long.clamp(-60.0, 60.0) - self.a_long) * 0.25;

        let drop = self.prev_speed - speed;
        if !s.airborne && drop > 5.0 {
            self.impact = Pulse::start(s.now_ms, 250, c.impact_gain * (drop / 20.0).clamp(0.3, 1.0));
        }
        if self.was_air && !s.airborne {
            self.landing = Pulse::start(
                s.now_ms,
                180,
                c.landing_gain * (self.prev_vertical.abs() / 15.0).clamp(0.2, 1.0),
            );
        }
        let gear = gear_for_speed(speed);
        if gear > self.prev_gear && s.throttle > 0.25 {
            self.shift = Pulse::start(s.now_ms, 120, c.shift_gain * s.throttle);
        }
        self.prev_gear = gear;

        let throttle = s.throttle.clamp(0.0, 1.0);
        let brake = s.brake.clamp(0.0, 1.0);

        // Left: a light hum while braking, and ABS pulses.
        let mut lt = 0.0f32;
        if !s.airborne && brake > 0.18 && speed > 3.0 {
            lt = c.brake_gain * brake;
        }
        // The strength of the ABS pulses: by the wheels' slip, or by how the body slows.
        let abs = if let Some(w) = &s.slip {
            let to = if !s.airborne && brake > 0.1 && speed > 3.0 { eased(w.brake, 0.08, 0.55) } else { 0.0 };
            self.wheel_lt = follow(self.wheel_lt, to, dt, 0.06, 0.12);
            if self.wheel_lt > 0.002 { c.wheel_abs_gain * self.wheel_lt } else { 0.0 }
        } else if !s.airborne
            && brake > c.abs_min_brake
            && speed > 3.0
            && (self.a_long < -c.abs_min_decel || slip > c.abs_min_slip_deg)
        {
            c.abs_gain * brake
        } else {
            0.0
        };
        if abs > 0.0 {
            self.abs_phase += TAU * c.abs_freq_hz.max(1.0) * dt;
            if self.abs_phase > TAU {
                self.abs_phase -= TAU;
            }
            lt = lt.max(abs * (0.5 + 0.5 * self.abs_phase.sin()));
        }

        // Right: launch slip, drift, upshifts and engine damage.
        let mut rt = 0.0f32;
        if let Some(w) = &s.slip {
            let mut to = 0.0f32;
            if !s.airborne && throttle > 0.1 && w.drive > 0.0 {
                let even = ((w.drive - 0.10) / 0.75).clamp(0.0, 1.0);
                // Half as strong from 25 m/s on.
                let fast = 1.0 - 0.5 * eased(speed, 5.0, 25.0);
                to = c.wheel_drive_gain * (0.55 * even + 0.45 * eased(w.drive, 0.10, 0.85)) * fast;
            }
            if !s.airborne && speed > c.drift_min_speed {
                to = to.max(c.wheel_side_gain * eased(w.side, 0.25, 0.75) * (speed / 15.0).clamp(0.0, 1.0));
            }
            self.wheel_rt = follow(self.wheel_rt, to, dt, 0.16, 0.26);
            rt = self.wheel_rt;
        } else {
            (self.wheel_lt, self.wheel_rt) = (0.0, 0.0);
        }
        if s.slip.is_none()
            && !s.airborne
            && throttle > c.launch_min_throttle
            && speed >= c.launch_min_speed
            && speed < c.launch_max_speed
            && self.a_long > 1.0
        {
            rt = rt.max(c.launch_gain * throttle * ((self.a_long - 1.0) / 5.0).clamp(0.0, 1.0));
        }
        if s.slip.is_none() && !s.airborne && speed > c.drift_min_speed && slip > c.drift_min_angle {
            let angle = ((slip - c.drift_min_angle) / (35.0 - c.drift_min_angle).max(1.0)).clamp(0.0, 1.0);
            rt = rt.max(c.drift_gain * angle * (speed / 15.0).clamp(0.0, 1.0));
        }
        if s.engine_health < 0.4 && throttle > 0.1 {
            self.damage_phase += TAU * c.damage_freq_hz * dt;
            if self.damage_phase > TAU {
                self.damage_phase -= TAU;
            }
            rt = rt.max(
                c.damage_gain * ((0.4 - s.engine_health) / 0.4) * throttle * (0.5 + 0.5 * self.damage_phase.sin()),
            );
        }
        rt = rt.max(self.shift.at(s.now_ms));
        let both = self.impact.at(s.now_ms).max(self.landing.at(s.now_ms));
        lt = lt.max(both);
        rt = rt.max(both);

        self.prev_speed = speed;
        self.prev_forward = forward;
        self.prev_vertical = vertical;
        self.was_air = s.airborne;
        (shape(lt, c), shape(rt, c))
    }
}

/// Gain, a cut-off below 0.02, a floor the motors can be felt at, and the cap.
fn shape(v: f32, c: &Config) -> f32 {
    if v.is_nan() || v <= 0.0 || c.gain <= 0.0 {
        return 0.0;
    }
    let v = v * c.gain;
    if v < 0.02 {
        return 0.0;
    }
    v.max(c.motor_floor).clamp(0.0, c.max_trigger)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether this is the test's own process, where the levels are its alone; otherwise runs it there.
    fn alone() -> bool {
        const CHILD: &str = "LARP_TEST_IMPULSE";
        if std::env::var_os(CHILD).is_some() {
            return true;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
            .env(CHILD, "1")
            .env("LARP_IMPULSE_WHEELS", "0")
            .env_remove("LARP_IMPULSE_COMFORT")
            .env_remove("LARP_IMPULSE_TEST")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains("1 passed;"), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
        false
    }

    #[test]
    fn the_grips_change_hands_once_and_come_back_as_they_were_asked_for() {
        if !alone() {
            return;
        }
        let asked = Feedback::current().motors(300, 700);
        assert!(!grip(asked), "the host's before a pad is ours");
        assert_eq!(handover(), None);
        DRIVING.store(true, Ordering::Release);
        assert!(!grip(asked), "the host's until it was told to rest");
        assert_eq!(handover().map(Motors::speeds), Some((0, 0)));
        handed_over();
        assert_eq!(handover(), None);
        assert!(grip(asked));
        let told = levels(now_ms(), true, [false; 2]);
        assert!(told.LeftMotor > 0.0 && told.RightMotor > told.LeftMotor, "{told:?}");
        DRIVING.store(false, Ordering::Release);
        assert_eq!(handover().map(Motors::speeds), Some((300, 700)));
        handed_over();
        assert_eq!(handover(), None);
        assert!(!grip(asked));
        // At the end nothing starts again.
        HOST_RESTS.store(true, Ordering::Release);
        OVER.store(true, Ordering::Release);
        assert_eq!(handover(), None);
    }

    /// Does `then` while a library named as the mod is loaded. Any will do: it is known by its name.
    fn with_impulse_vi(then: impl FnOnce()) {
        use std::os::windows::ffi::OsStrExt;
        let dir = std::env::temp_dir().join(format!("tequila-impulse-vi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("impulse_vi.asi");
        std::fs::copy(std::path::Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/version.dll"), &file).unwrap();
        let wide: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a system library under another name; it is let go again below.
        let module = unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryW(wide.as_ptr()) };
        assert!(!module.is_null());
        then();
        // SAFETY: loaded above, and nothing of it is used.
        unsafe { windows_sys::Win32::Foundation::FreeLibrary(module) };
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn impulse_vi_keeps_the_triggers_when_it_is_loaded() {
        if !alone() {
            return;
        }
        // Before there is a pad nothing is decided: the mods may still be loading.
        assert!(!wants_pad());
        with_impulse_vi(|| {
            pads(true, 0.0, 0.0);
            assert!(!wants_pad(), "the mod's");
        });
        assert!(!wants_pad(), "asked once");
    }

    #[test]
    fn the_triggers_are_ours_without_impulse_vi() {
        if !alone() {
            return;
        }
        pads(true, 0.0, 0.0);
        assert!(wants_pad());
        with_impulse_vi(|| assert!(wants_pad(), "asked once"));
    }

    fn car(ms: u64, speed: f32, forward: f32, lateral: f32, throttle: f32, brake: f32) -> Sample {
        Sample {
            valid: true,
            airborne: false,
            speed,
            local: [lateral, forward, 0.0],
            engine_health: 1.0,
            throttle,
            brake,
            now_ms: ms,
            slip: None,
        }
    }

    fn run(samples: &[Sample]) -> Vec<(f32, f32)> {
        let mut e = Engine::default();
        let c = Config::with_gain(1.0);
        samples.iter().map(|s| e.update(s, &c)).collect()
    }

    #[test]
    fn on_foot_and_the_first_reading_are_silent() {
        assert_eq!(run(&[Sample::default()]), [(0.0, 0.0)]);
        assert_eq!(run(&[car(0, 20.0, 20.0, 0.0, 1.0, 0.0)]), [(0.0, 0.0)]);
    }

    #[test]
    fn steady_cruise_is_silent() {
        let s: Vec<_> = (0..60).map(|i| car(i * 16, 20.0, 20.0, 0.0, 0.3, 0.0)).collect();
        assert!(run(&s).iter().all(|&m| m == (0.0, 0.0)));
    }

    #[test]
    fn light_braking_hums_the_left_trigger_only() {
        let s: Vec<_> = (0..10).map(|i| car(i * 16, 20.0, 20.0, 0.0, 0.0, 0.4)).collect();
        let last = *run(&s).last().unwrap();
        // 0.14 x 0.4 is below the floor the motor is felt at, so the floor.
        assert_eq!(last, (0.08, 0.0));
    }

    #[test]
    fn hard_braking_that_slows_the_car_pulses() {
        // 1 m/s lost per 16 ms reading: about 60 m/s² of deceleration.
        let s: Vec<_> =
            (0..40).map(|i| car(i * 16, 30.0 - i as f32, 30.0 - i as f32, 0.0, 0.0, 1.0)).collect();
        let left: Vec<f32> = run(&s).iter().skip(5).map(|m| m.0).collect();
        let (lo, hi) = left.iter().fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
        assert!(hi > 0.2 && hi - lo > 0.05, "ABS should pulse: {left:?}");
    }

    #[test]
    fn a_drift_rumbles_the_right_trigger() {
        let s: Vec<_> = (0..10).map(|i| car(i * 16, 15.0, 10.0, 8.0, 0.5, 0.0)).collect();
        let last = *run(&s).last().unwrap();
        assert!(last.1 > 0.2, "{last:?}");
        assert_eq!(last.0, 0.0);
    }

    #[test]
    fn a_slow_turn_sliding_at_the_centre_is_no_drift() {
        // A rear-steered forklift turning at 6 m/s: its centre slides sideways
        // well past the drift angle, with no throttle (the game drives it).
        let s: Vec<_> = (0..30).map(|i| car(i * 16, 6.0, 4.5, 4.0, 0.0, 0.0)).collect();
        assert!(run(&s).iter().all(|&m| m == (0.0, 0.0)), "{:?}", run(&s));
    }

    #[test]
    fn an_impact_pulses_both_and_fades() {
        let mut s: Vec<_> = (0..5).map(|i| car(i * 16, 25.0, 25.0, 0.0, 0.0, 0.0)).collect();
        s.push(car(80, 5.0, 5.0, 0.0, 0.0, 0.0));
        s.push(car(400, 5.0, 5.0, 0.0, 0.0, 0.0));
        let out = run(&s);
        let hit = out[5];
        assert!(hit.0 > 0.5 && hit.1 > 0.5, "{hit:?}");
        assert_eq!(out[6], (0.0, 0.0), "faded after 250 ms");
    }

    #[test]
    fn gain_zero_silences_and_weak_levels_are_cut() {
        let c = Config { gain: 0.0, ..Config::with_gain(1.0) };
        assert_eq!(shape(0.5, &c), 0.0);
        let c = Config::with_gain(1.0);
        assert_eq!(shape(0.01, &c), 0.0);
        assert_eq!(shape(0.03, &c), 0.08, "raised to the floor");
        assert_eq!(shape(2.0, &c), 1.0);
    }

    fn car_in_air(ms: u64, speed: f32, vertical: f32) -> Sample {
        Sample { airborne: true, local: [0.0, speed, vertical], ..car(ms, speed, speed, 0.0, 0.0, 0.0) }
    }

    /// The peak of each trigger over `samples`.
    fn peak(samples: &[Sample]) -> (f32, f32) {
        run(samples).into_iter().fold((0.0f32, 0.0f32), |(l, r), (a, b)| (l.max(a), r.max(b)))
    }

    #[test]
    fn a_landing_is_felt_in_both_triggers() {
        let mut landing: Vec<_> = (0..5).map(|i| car_in_air(i * 16, 20.0, -12.0)).collect();
        assert_eq!(peak(&landing), (0.0, 0.0));
        landing.push(car(80, 20.0, 20.0, 0.0, 0.0, 0.0));
        let (left, right) = peak(&landing);
        assert!(left > 0.2 && left == right, "{left} {right}");
    }

    #[test]
    fn wheelspin_upshifts_and_a_damaged_engine_shake_the_right_trigger_only() {
        // Full gas from 1.2 m/s, gaining 0.1 m/s per 16 ms reading.
        let launch: Vec<_> =
            (0..30).map(|i| car(i * 16, 1.2 + i as f32 * 0.1, 1.2 + i as f32 * 0.1, 0.0, 1.0, 0.0)).collect();
        // Gear 2 to 3 at 12 m/s, on light gas (below the launch's).
        let shift: Vec<_> = (0..6).map(|i| car(i * 16, 11.0 + i as f32 * 0.4, 11.0 + i as f32 * 0.4, 0.0, 0.5, 0.0)).collect();
        let damage: Vec<_> =
            (0..30).map(|i| Sample { engine_health: 0.1, ..car(i * 16, 10.0, 10.0, 0.0, 0.5, 0.0) }).collect();
        for samples in [launch, shift, damage] {
            let (left, right) = peak(&samples);
            assert!(left == 0.0 && right > 0.0, "{left} {right}");
        }
    }

    /// With the wheels read, their slip decides and the body's speed does not.
    #[test]
    fn the_wheels_slip_goes_before_the_bodys_speed() {
        let with = |slip: wheels::Slip, throttle: f32, brake: f32| -> Vec<Sample> {
            (0..60)
                .map(|i| Sample {
                    slip: Some(slip),
                    // Gains speed as a launch does and slides as a drift does, to the body.
                    ..car(i * 16, 10.0 + i as f32 * 0.03, 10.0 + i as f32 * 0.03, 8.0, throttle, brake)
                })
                .collect()
        };
        let grip = wheels::Slip::default();
        assert_eq!(peak(&with(grip, 1.0, 0.0)), (0.0, 0.0));
        let spin = with(wheels::Slip { drive: 0.8, ..grip }, 1.0, 0.0);
        let slide = with(wheels::Slip { side: 0.8, ..grip }, 0.3, 0.0);
        let lock = with(wheels::Slip { brake: 1.0, ..grip }, 0.0, 1.0);
        for (samples, right) in [(&spin, true), (&slide, true), (&lock, false)] {
            let (l, r) = peak(samples);
            assert!(if right { r > 0.15 && l == 0.0 } else { l > 0.25 && r == 0.0 }, "{l} {r}");
        }
    }

    /// A crash is felt while the player drives, and not while the game is paused, by whichever of its flags.
    #[test]
    fn nothing_is_felt_of_the_vehicle_while_the_game_is_paused() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

        // The levels and the model are the process's.
        if !alone() {
            return;
        }
        // What `mouselook::paused` reads of the image: the player, and the front end's, the player's, the menu's and the system's pause.
        const PLAYER: usize = 0x0ab5_6e38;
        const PAUSES: [usize; 4] = [0x0984_8c01, 0x0abb_e2e0, 0x0abb_e2e1, 0x0744_6278];
        // SAFETY: room of our own; only the pages that are read are there.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x0b00_0000, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        for at in PAUSES.into_iter().chain([PLAYER]) {
            // SAFETY: within that room.
            assert!(!unsafe { VirtualAlloc((base + at) as _, 8, MEM_COMMIT, PAGE_READWRITE) }.is_null());
        }
        let at_speed = |speed: f32| {
            std::thread::sleep(Duration::from_millis(16));
            // SAFETY: `base` has all that is read with the wheels switched off.
            unsafe { vehicle(base, Some(Vehicle { airborne: false, speed, local: [0.0, speed, 0.0], engine_health: 1.0 })) };
        };
        let felt = || (load(&VEHICLE_LT), load(&VEHICLE_RT));

        for pause in PAUSES {
            at_speed(25.0);
            at_speed(5.0);
            assert!(felt().0 > 0.0 && felt().1 > 0.0, "a crash is felt: {:?}", felt());
            // SAFETY: on pages of ours.
            unsafe {
                ((base + PLAYER) as *mut u64).write(1);
                ((base + pause) as *mut u8).write(1);
            }
            let before = now_ms();
            at_speed(25.0);
            assert_eq!(felt(), (0.0, 0.0), "{pause:#x}");
            assert!(VEHICLE_AT.load(Ordering::Relaxed) >= before);
            assert_eq!(MODEL.lock().unwrap().0.prev_speed, 5.0, "the model stays as it is");
            // SAFETY: as above. (Without a player nothing else of the image is read.)
            unsafe {
                ((base + PLAYER) as *mut u64).write(0);
                ((base + pause) as *mut u8).write(0);
            }
        }
    }

    #[test]
    fn the_test_cycle_covers_every_motor() {
        assert_eq!(test_levels(0), (0.0, 0.0, 1.0, 0.0));
        assert_eq!(test_levels(2_500), (0.0, 0.0, 0.0, 1.0));
        assert_eq!(test_levels(9_000), (1.0, 1.0, 1.0, 1.0));
        assert_eq!(test_levels(11_000), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn vibration_reports_deduplicate_idle_and_tiny_deltas() {
        let t0 = Instant::now();
        let zero = GamepadVibration::default();
        let active = GamepadVibration { LeftMotor: 0.2, ..zero };
        let tiny = GamepadVibration { LeftMotor: 0.203, ..zero };
        let bigger = GamepadVibration { LeftMotor: 0.25, ..zero };

        let should_send = |last, next, now| should_send(last, next, now, TRIGGER_EPS);
        assert!(should_send(None, zero, t0));
        assert!(!should_send(Some((zero, t0)), zero, t0 + Duration::from_secs(5)));
        assert!(should_send(Some((zero, t0)), active, t0 + OUTPUT));
        assert!(!should_send(Some((active, t0)), tiny, t0 + OUTPUT));
        assert!(should_send(Some((active, t0)), active, t0 + KEEPALIVE));
        assert!(should_send(Some((active, t0)), bigger, t0 + OUTPUT));
        assert!(should_send(Some((active, t0)), zero, t0 + OUTPUT));
    }

    #[test]
    fn a_trigger_hears_of_fewer_changes_than_a_grip_but_always_of_its_end() {
        let t0 = Instant::now();
        let at = |level| GamepadVibration { RightTrigger: level, ..Default::default() };
        let sends = |from, to, eps| should_send(Some((at(from), t0)), at(to), t0 + OUTPUT, eps);
        assert!(!sends(0.20, 0.215, TRIGGER_EPS) && sends(0.20, 0.23, TRIGGER_EPS));
        assert!(sends(0.20, 0.215, CHANGE_EPS), "without LARP_IMPULSE_COMFORT=1");
        assert!(sends(0.01, 0.0, TRIGGER_EPS) && sends(0.0, 0.01, TRIGGER_EPS));
        let grip = |level| GamepadVibration { LeftMotor: level, ..Default::default() };
        assert!(should_send(Some((grip(0.2), t0)), grip(0.21), t0 + OUTPUT, TRIGGER_EPS));
    }

    #[test]
    fn a_strong_trigger_level_is_held_below_the_ceiling_and_a_weak_one_is_kept() {
        assert_eq!([0.08, 0.14, KNEE].map(|level| felt(level, false, true)), [0.08, 0.14, KNEE]);
        let strong: Vec<f32> = (0..=75).map(|i| felt(KNEE + i as f32 / 100.0, false, true)).collect();
        assert!(strong.windows(2).all(|w| w[0] < w[1] && w[1] - w[0] <= 0.0101), "still louder for more, and no step: {strong:?}");
        assert!(strong.iter().all(|&level| level < CEILING));
        assert_eq!([0.02, 0.55, 1.0].map(|level| felt(level, false, false)), [0.02, 0.55, 1.0], "without LARP_IMPULSE_COMFORT=1");
        // Around the level it begins at, a motor doesn't go on and off.
        assert_eq!(felt(0.055, false, true), 0.0);
        assert!(felt(0.055, true, true) > RESTS);
    }

    #[test]
    fn the_triggers_are_softened_only_for_whoever_asks() {
        assert!([None, Some(""), Some("0"), Some("off"), Some("2")].iter().all(|v| !comfort_asked(*v)));
        assert!([Some("1"), Some(" 1 "), Some("on"), Some("TRUE")].iter().all(|v| comfort_asked(*v)));
        // What a wheelspin's level is on the motor, with nothing set.
        if !alone() {
            return;
        }
        DRIVING.store(true, Ordering::Release);
        VEHICLE_RT.store(0.55f32.to_bits(), Ordering::Relaxed);
        VEHICLE_AT.store(1_000, Ordering::Relaxed);
        assert_eq!(levels(1_000, true, [false; 2]).RightTrigger, f64::from(0.55f32));
    }

    #[test]
    fn the_gentle_pulses_are_slower_and_nothing_else_differs() {
        let (was, now) = (Config::with_gain(1.0), Config::with_gain(1.0).gentle(true));
        // Six levels of the output to a wave at least.
        assert!([now.abs_freq_hz, now.damage_freq_hz].iter().all(|hz| 50.0 / hz >= 6.0));
        let back = Config { abs_freq_hz: was.abs_freq_hz, damage_freq_hz: was.damage_freq_hz, ..now };
        assert_eq!(format!("{back:?}"), format!("{was:?}"));
        assert_eq!(format!("{:?}", was.gentle(false)), format!("{was:?}"));
    }

    /// Each way of turning the vibration off reaches a trigger that is shaking, with no new reading of the vehicle.
    #[test]
    fn vibration_off_silences_the_triggers_at_once() {
        // The levels and the settings are the process's.
        if !alone() {
            return;
        }
        let now = now_ms();
        VEHICLE_LT.store(0.6f32.to_bits(), Ordering::Relaxed);
        VEHICLE_RT.store(0.6f32.to_bits(), Ordering::Relaxed);
        VEHICLE_AT.store(now, Ordering::Relaxed);
        let triggers = |games| {
            let told = levels(now, games, [true; 2]);
            assert_eq!((told.LeftMotor, told.RightMotor), (0.0, 0.0));
            (told.LeftTrigger > 0.0, told.RightTrigger > 0.0)
        };
        assert_eq!(triggers(true), (true, true));
        assert_eq!(triggers(false), (false, false), "another window");
        feedback::set_feedback_strength(0);
        assert_eq!(triggers(true), (false, false), "the game's slider");
        feedback::set_feedback_strength(10);
        assert_eq!(triggers(true), (true, true));
    }
}
