//! The Enhanced style of a DualSense's trigger effects, for both versions: `LARP_DS_TRIGGER_STYLE`, on unless it is `ps5` (the PS5's own).
//!
//! - R2 has a pull of its own for each kind of gun, and while a gun keeps firing, a buzz at that kind's pace;
//! - L2 is a pedal that gets firmer along its way in a car, an even lever on a motorcycle, and pulses while the wheels lock under the brakes;
//! - a change of gear lets R2 go, pushes it back and shakes it for a moment.
//!
//! The title says what is going on: its own effects, asked for as on a PS5, are what these take the place of, and where it asks for nothing of
//! the kind there is nothing here either. The weapon in hand, the kind of vehicle and the gear are read in the title's own trigger code, on its
//! thread; the wheels' slip comes from the reader of the Xbox pads' trigger feedback.
//!
//! The guns' pulls, the pulses on the brake, the steps of a gear change and where the title keeps the weapon and the gear are from Enhanced
//! DualSense by lagman (kGierek/enhanced-triggers, GPL-3.0-or-later). By its notes the gear and the steps of its change are mitschud's, and the
//! title's trigger effects are lobomfz/VIctory-xmem#273's.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Instant;

/// A trigger effect as the pad takes it: the mode and its ten values. All nought: none.
pub type Effect = [u8; 11];

const RESISTS: u8 = 0x21;
const PULL: u8 = 0x25;
const SHAKES: u8 = 0x26;

/// The title's weapon groups (`joaat("GROUP_<NAME>")`).
mod group {
    pub const PISTOL: u32 = 0x18d5_fa97;
    pub const REVOLVER: u32 = 0xbe5b_8969;
    pub const SMG: u32 = 0xc6e9_a5c5;
    pub const RIFLE: u32 = 0x39d5_c192;
    pub const REPEATER: u32 = 0xdc8f_b3e9;
    pub const MG: u32 = 0x451b_04bc;
    pub const SHOTGUN: u32 = 0x3343_1399;
    pub const SNIPER: u32 = 0xb7bb_d827;
    pub const HEAVY: u32 = 0xa27a_4f9f;
    pub const LAUNCHER: u32 = 0x9928_27f7;
}

/// The title's vehicle classes this knows pedals for.
const CAR: u8 = 0;
const MOTORCYCLE: u8 = 7;

/// How both versions say "no effect" in the title's own words.
const OFF: u8 = 0x05;

/// A moment of a change of gear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shift {
    LetsGo,
    Pushes,
    Shakes,
}

/// What goes on in the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Now {
    /// The group of the weapon in hand (0: none).
    group: u32,
    /// The class of the vehicle the player drives.
    class: Option<u8>,
    shift: Option<Shift>,
    /// The wheels lock under the brakes: whether the pulse is in its firm half.
    abs: Option<bool>,
}

/// The force of each zone of a resistance or a shaking, 1 to 8 (0: none).
fn zones(e: &Effect) -> [u8; 10] {
    let (mask, force) = (u16::from_le_bytes([e[1], e[2]]), u32::from_le_bytes([e[3], e[4], e[5], e[6]]));
    std::array::from_fn(|zone| if mask >> zone & 1 == 0 { 0 } else { (force >> (3 * zone) & 7) as u8 + 1 })
}

fn packed(mode: u8, zones: [u8; 10], hz: u8) -> Effect {
    let (mut mask, mut force) = (0u16, 0u32);
    for (zone, &s) in zones.iter().enumerate().filter(|(_, s)| **s > 0) {
        mask |= 1 << zone;
        force |= u32::from(s.min(8) - 1) << (3 * zone);
    }
    if mask == 0 {
        return [0; 11];
    }
    let ([m0, m1], [f0, f1, f2, f3]) = (mask.to_le_bytes(), force.to_le_bytes());
    [mode, m0, m1, f0, f1, f2, f3, 0, 0, hz, 0]
}

/// Resistance from zone `start` on, after which the trigger breaks in zone `end`.
fn pull(start: u8, end: u8, strength: u8) -> Effect {
    let [m0, m1] = (1u16 << start | 1 << end).to_le_bytes();
    [PULL, m0, m1, strength - 1, 0, 0, 0, 0, 0, 0, 0]
}

/// R2 with a gun of this group drawn, and how it shakes while the gun keeps firing: the force and the pace (none: the title's own). No pull
/// ends behind zone 6 (72% of the way): the title fires at 75%, and a break after the shot is felt as late.
fn gun(group: u32) -> Option<(Effect, Option<(u8, Option<u8>)>)> {
    Some(match group {
        // Short, then a crisp break.
        group::PISTOL => (pull(3, 5, 5), None),
        // Long and heavy, as it cocks the hammer.
        group::REVOLVER => (pull(2, 6, 7), None),
        group::SNIPER => (pull(4, 5, 3), None),
        group::REPEATER => (pull(3, 5, 4), None),
        group::RIFLE => (pull(3, 6, 5), Some((6, Some(10)))),
        group::SMG => (pull(3, 5, 3), Some((4, Some(14)))),
        group::SHOTGUN => (pull(3, 6, 6), Some((8, None))),
        group::MG | group::HEAVY => (pull(3, 6, 7), Some((8, Some(9)))),
        group::LAUNCHER => (pull(2, 6, 8), None),
        _ => return None,
    })
}

/// Whether the title has its brake on L2: a resistance after some free way. The one for aiming begins at once.
fn is_brake(e: &Effect) -> bool {
    e[0] == RESISTS && zones(e)[..3] == [0; 3]
}

/// The brake of this class of vehicle in place of the title's, as much firmer as the title's own is for a heavy one.
fn brake(title: &Effect, class: u8) -> Option<[u8; 10]> {
    let most = zones(title).into_iter().max().unwrap_or(0);
    match class {
        CAR => {
            let most = (most + 2).min(8);
            Some(std::array::from_fn(|zone| (most * (zone as u8).saturating_sub(2)).div_ceil(7)))
        }
        MOTORCYCLE => Some(std::array::from_fn(|zone| if zone < 2 { 0 } else { most })),
        _ => None,
    }
}

/// The title's effects on L2 and R2 in the Enhanced style.
fn styled([mut left, mut right]: [Effect; 2], now: &Now) -> [Effect; 2] {
    if let Some((drawn, fires)) = gun(now.group) {
        match (right[0], fires) {
            (PULL, _) => right = drawn,
            (SHAKES, Some((force, hz))) => right = packed(SHAKES, zones(&right).map(|s| if s > 0 { force } else { 0 }), hz.unwrap_or(right[9])),
            _ => {}
        }
    }
    let Some(class) = now.class else { return [left, right] };
    if is_brake(&left)
        && let Some(mut pedal) = brake(&left, class)
    {
        if now.abs == Some(true) {
            for s in pedal.iter_mut().filter(|s| **s > 0) {
                *s = (*s + 3).min(8);
            }
        }
        left = packed(RESISTS, pedal, 0);
    }
    if let (Some(shift), CAR | MOTORCYCLE, 0 | OFF | RESISTS) = (now.shift, class, right[0]) {
        right = match shift {
            Shift::LetsGo => [0; 11],
            Shift::Pushes => packed(RESISTS, [6; 10], 0),
            Shift::Shakes => packed(SHAKES, [5; 10], 60),
        };
    }
    [left, right]
}

/// Whether the player leaves the Enhanced style on.
pub fn enhanced() -> bool {
    static ASKED: LazyLock<bool> = LazyLock::new(|| asks(std::env::var("LARP_DS_TRIGGER_STYLE").ok().as_deref()));
    *ASKED
}

fn asks(word: Option<&str>) -> bool {
    !word.is_some_and(|word| ["ps5", "off", "0"].iter().any(|own| word.trim().eq_ignore_ascii_case(own)))
}

fn now_ms() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64
}

/// What the title's threads tell of the vehicle, for the pads' threads.
#[derive(Clone, Copy, Debug, Default)]
struct Drive {
    class: Option<u8>,
    gear: Option<i32>,
    shift_at: Option<u64>,
    /// When the wheels last locked, and when they began to.
    locks: Option<(u64, u64)>,
}

/// How long the steps of a change of gear last (ms).
const STEPS: [(Shift, u64); 3] = [(Shift::LetsGo, 70), (Shift::Pushes, 45), (Shift::Shakes, 65)];
/// Half a pulse of the brake: 13 a second.
const HALF_PULSE_MS: u64 = 38;
/// The wheels are read again long before this; older news is none (a menu is open).
const NEWS_MS: u64 = 150;

impl Drive {
    /// The vehicle and its gear now: a gear that follows another one is a change, the first one seen is none.
    fn sees(&mut self, class: Option<u8>, gear: Option<i32>, ms: u64) {
        if class.is_none() {
            *self = Self::default();
            return;
        }
        if self.class == class && matches!((self.gear, gear), (Some(was), Some(is)) if was != is) {
            self.shift_at = Some(ms);
        }
        (self.class, self.gear) = (class, gear);
    }

    fn brakes(&mut self, lock: bool, ms: u64) {
        self.locks = match self.locks {
            _ if !lock => None,
            Some((last, since)) if ms.saturating_sub(last) < NEWS_MS => Some((ms, since)),
            _ => Some((ms, ms)),
        };
    }

    fn now(&self, group: u32, ms: u64) -> Now {
        let shift = self.shift_at.and_then(|at| {
            let mut left = ms.saturating_sub(at);
            STEPS.iter().find(|(_, lasts)| left < *lasts || { left -= lasts; false }).map(|(step, _)| *step)
        });
        let abs = self.locks.filter(|(last, _)| ms.saturating_sub(*last) < NEWS_MS).map(|(_, since)| (ms - since) / HALF_PULSE_MS % 2 == 0);
        Now { group, class: self.class, shift, abs }
    }
}

static DRIVE: Mutex<Drive> = Mutex::new(Drive { class: None, gear: None, shift_at: None, locks: None });
static GROUP: AtomicU32 = AtomicU32::new(0);

fn drive() -> std::sync::MutexGuard<'static, Drive> {
    DRIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the mod this is from is loaded, by the name it is shipped under: the triggers are its own then. Asked once, when the title first
/// tells something: the mods are loaded by then.
fn left_to_mod() -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    static MOD: LazyLock<bool> = LazyLock::new(|| {
        // SAFETY: asks for a loaded module by its name and changes nothing.
        let there = !unsafe { GetModuleHandleW(windows_sys::w!("EnhancedTriggers.asi")) }.is_null();
        if there {
            tracing::info!("trigger style: left to the mod Enhanced DualSense (EnhancedTriggers.asi)");
        }
        there
    });
    *MOD
}

/// The title has told of a weapon or a vehicle: the style is in force.
static TOLD: AtomicBool = AtomicBool::new(false);

/// The weapon in hand is one of this group of the title's (0: none).
pub fn holds(group: u32) {
    GROUP.store(group, Relaxed);
    TOLD.store(!left_to_mod(), Relaxed);
}

/// The player drives a vehicle of this class of the title's (none: on foot), in this gear if it is known.
pub fn drives(class: Option<u8>, gear: Option<i32>) {
    drive().sees(class, gear, now_ms());
    TOLD.store(!left_to_mod(), Relaxed);
}

/// The effects to send for the title's own on L2 and R2: those, unless the Enhanced style is asked for.
pub fn effects(title: [Effect; 2]) -> [Effect; 2] {
    if !enhanced() || !TOLD.load(Relaxed) {
        return title;
    }
    let now = drive().now(GROUP.load(Relaxed), now_ms());
    styled(title, &now)
}

/// Whether anything here is asked for: the Enhanced style, the road in the grips ([`road`]), or hits and doors ([`knocks`]).
pub fn asked() -> bool {
    enhanced() || road::strength() > 0.0 || knocks::on()
}

/// A DualSense that can feel any of this is there: without one nothing is read of the title.
static PAD: AtomicBool = AtomicBool::new(false);

/// Whether a DualSense is there now, told by whoever reads the pads.
pub fn felt(there: bool) {
    PAD.store(there, Relaxed);
}

/// Whether the wheels are to be read: something is asked for and can be felt, and the player drives a car or a motorcycle.
pub fn wants_wheels() -> bool {
    asked() && looks(PAD.load(Relaxed), drive().class)
}

fn looks(pad: bool, class: Option<u8>) -> bool {
    pad && matches!(class, Some(CAR | MOTORCYCLE))
}

/// How hard the wheels slip under the brakes, 0 to 1, with the brake pulled so far.
pub fn wheels(slip: f32, brake: f32) {
    drive().brakes(slip > 0.1 && brake > 0.1, now_ms());
}

// Build 1.0.2.1, from the image's start.

/// The lookup of the key for the weapon in hand, called each frame in the title's trigger code.
pub const WEAPON_CALL: usize = 0xd1_ace2;
/// That call as it is: `call 0xd1b090`.
pub const WEAPON_CALL_IS: [u8; 5] = [0xe8, 0xa9, 0x03, 0, 0];
const WEAPON: usize = 0xd1_b090;
/// The group of a weapon by its hash (behind GET_WEAPONTYPE_GROUP).
const GROUP_OF: usize = 0x213_c320;
const GROUP_OF_IS: [u8; 5] = [0x48, 0x83, 0xec, 0x28, 0xe8];
/// The handling component by a vehicle's id, and the gear in it.
const HANDLING: usize = 0x505_6860;
const HANDLING_IS: [u8; 8] = [0x89, 0xc8, 0x25, 0, 0, 0x3e, 0, 0x3d];
const GEAR: usize = 0xd4;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// A value of our own process; none for an address that is not there.
fn read<T: Copy>(at: usize) -> Option<T> {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    let mut out = std::mem::MaybeUninit::<T>::uninit();
    let mut got = 0;
    // SAFETY: writes into `out` only; a bad address only fails.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, out.as_mut_ptr().cast(), size_of::<T>(), &mut got) };
    // SAFETY: all of it was written, and every `T` here is a plain number.
    (ok != 0 && got == size_of::<T>()).then(|| unsafe { out.assume_init() })
}

/// Has the weapon in hand read from now on: `place` puts a function in the place of the call at an address that holds these five bytes. False:
/// this is off, or the image is not as expected; the title's own effects stay then.
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped, and nothing of it runs yet.
pub unsafe fn install(base: usize, size: usize, place: impl FnOnce(usize, &[u8; 5], usize) -> Result<(), String>) -> bool {
    if !asked() {
        return false;
    }
    if size < HANDLING + HANDLING_IS.len() || read(base + GROUP_OF) != Some(GROUP_OF_IS) || read(base + HANDLING) != Some(HANDLING_IS) {
        tracing::warn!("trigger style and road feel: none, this is not the build they know");
        return false;
    }
    BASE.store(base, Relaxed);
    if road::strength() > 0.0 {
        tracing::info!("road feel: on (LARP_DS_ROAD_FEEL)");
    }
    if knocks::on() {
        tracing::info!("hits and the car's door in the grips: on (LARP_DS_KNOCKS)");
    }
    if !enhanced() {
        return true;
    }
    if let Err(why) = place(base + WEAPON_CALL, &WEAPON_CALL_IS, weapon as *const () as usize) {
        tracing::warn!(why, "trigger style: the PS5's, the weapon in hand cannot be read");
        return false;
    }
    tracing::info!("trigger style: Enhanced (guns, brakes, gears; LARP_DS_TRIGGER_STYLE)");
    true
}

/// In the place of the title's lookup, with its arguments.
unsafe extern "system" fn weapon(out: *mut u32, held: usize) -> u32 {
    static HASH: AtomicU32 = AtomicU32::new(0);
    let base = BASE.load(Relaxed);
    // SAFETY: the function the title calls here, with what it calls it with.
    let done = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(*mut u32, usize) -> u32>(base + WEAPON)(out, held) };
    if !PAD.load(Relaxed) {
        return done;
    }
    let hash = read::<usize>(held.wrapping_add(0x28)).and_then(|info| read::<u32>(info.wrapping_add(0x20))).unwrap_or(0);
    if HASH.swap(hash, Relaxed) != hash {
        // SAFETY: a lookup of the title's that only reads, on the title's thread; its start was checked.
        let group = if hash == 0 { 0 } else { unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u32) -> u32>(base + GROUP_OF)(hash) } };
        holds(group);
        tracing::debug!(weapon = format_args!("{hash:#010x}"), group = format_args!("{group:#010x}"), "trigger style: another weapon");
    }
    done
}

/// The vehicle the player is in (0: none), told each frame in the title's trigger code.
///
/// # Safety
/// On the title's thread; `vehicle` is the title's object.
pub unsafe fn vehicle(vehicle: usize) {
    let base = BASE.load(Relaxed);
    if base == 0 || !PAD.load(Relaxed) {
        return;
    }
    let class = (vehicle != 0).then(|| read::<u8>(vehicle + 250)).flatten();
    let gear = class.filter(|class| matches!(*class, CAR | MOTORCYCLE)).and_then(|_| read::<u32>(vehicle + 156)).and_then(|id| {
        // SAFETY: a lookup of the title's that only reads, with the id of its own vehicle; its start was checked.
        let handling = unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u32) -> usize>(base + HANDLING)(id) };
        (handling != 0).then(|| read::<i32>(handling + GEAR)).flatten().filter(|gear| (0..=32).contains(gear))
    });
    drives(class, gear);
}

pub mod knocks;
pub mod range;
pub mod road;
pub mod twin;

#[cfg(test)]
mod tests;
