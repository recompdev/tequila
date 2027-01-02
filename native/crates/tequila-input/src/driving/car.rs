//! What the car the player drives does at this moment, out of the title's own data.
//!
//! It is read where the title itself looks at that car for the triggers of a pad: once a frame, on its own thread, right after its own look
//! ([`larp_loader::vehicle_notch`]). There the title has just followed the same pointers, to the car, its parts and every wheel (`+0xD1BC90`). A part is
//! asked for by the title's own functions, which know of a car that has gone, and everything behind them is copied through Windows, which fails where
//! nothing is and never ends the game. What is copied has to name the car as its own.
//!
//! The wheels' layout and its bounds are those of ImpulseTriggersVI by okone1995 as Darner has them (`impulse/wheels.rs`, both GPL-3.0-or-later), each
//! compared with code of the title's that reads the same place ([`READS`]). The gearbox, the springs and the brakes' own anti-lock were found there.
//! ImpulseTriggersVI has them from DriveLab (MIT, Copyright (c) 2026 DriveLab contributors; LICENSES/DriveLab.txt).

use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};

/// A vehicle's part in the physics by its number, and the speed of that: `fn(part, &mut [f32; 4])`.
pub(super) const PHYSICS: usize = 0x50B_B780;
pub(super) const VELOCITY: usize = 0x4E4_0A00;
/// Its wheels and its gearbox by its number.
pub(super) const WHEELS: usize = 0x515_D910;
pub(super) const GEARBOX: usize = 0x505_6860;
/// The table of functions the wheels' part begins with.
const WHEELS_TABLE: u64 = 0x654_5ED0;

/// The title's script function for an entity's speed by its directions (the names are not in the program, its id is), and the function that does it: that
/// one asks [`PHYSICS`] and [`VELOCITY`].
#[cfg(test)]
pub(super) const SPEED_VECTOR: (u64, usize) = (0x95BE_623A_0D24_F67E, 0x3C0_A880);
/// Who of the title's calls what: the place of the call, and the function.
const CALLS: [(&str, usize, usize); 5] = [
    ("the script function for a speed", 0x3C0_A8BF, 0x208_4AF0),
    ("a vehicle's physics", 0x208_4B35, PHYSICS),
    ("a vehicle's speed", 0x208_4B48, VELOCITY),
    ("a vehicle's wheels", 0xD1_BDE8, WHEELS),
    ("a vehicle's gearbox", 0xC0_9516, GEARBOX),
];
/// Where the title reads the same places as this does.
const READS: [(&str, usize, &[u8]); 18] = [
    ("a vehicle's number", 0xD1_BD0A, &[0x8B, 0x8F, 0x9C, 0, 0, 0]),
    ("its kind", 0xD1_BCD8, &[0x80, 0xBF, 0xFA, 0, 0, 0, 0x08]),
    ("its directions", 0x208_4B73, &[0xC5, 0xF8, 0x59, 0x4F, 0x40, 0xC5, 0xF8, 0x59, 0x5F, 0x50, 0xC5, 0xF8, 0x59, 0x47, 0x60]),
    ("how many wheels", 0xD1_BDF6, &[0x8B, 0x88, 0x94, 0, 0, 0]),
    ("the wheels", 0xD1_BE15, &[0x48, 0x8B, 0x90, 0x98, 0, 0, 0]),
    ("a wheel's motion", 0xD1_BE46, &[0x49, 0x8B, 0x8F, 0x88, 0x11, 0, 0]),
    ("its anti-lock", 0xD1_BE59, &[0x83, 0x79, 0x60, 0]),
    ("how fast it turns", 0x4E_DEE2, &[0xC5, 0xFA, 0x10, 0x40, 0x14]),
    ("its size", 0x4E_DE93, &[0xC5, 0x7A, 0x10, 0x87, 0x90, 0x12, 0, 0]),
    ("the speed under it", 0x4E_DFD8, &[0xC5, 0xF8, 0x28, 0x87, 0x90, 0x0B, 0, 0]),
    ("its slip", 0x6A_DD42, &[0xC5, 0xFB, 0x10, 0xB6, 0x60, 0x0B, 0, 0]),
    ("what it touches", 0x24F_2FC2, &[0x83, 0xB9, 0xA0, 0, 0, 0, 0]),
    ("its spring", 0x24F_2FE4, &[0xC5, 0xFA, 0x5C, 0xB1, 0x84, 0, 0, 0]),
    ("whose it is", 0x24F_2AFC, &[0x48, 0x8B, 0x87, 0x60, 0x11, 0, 0]),
    ("whether it is driven", 0x4E_E04A, &[0x4C, 0x8B, 0xBF, 0x98, 0x11, 0, 0, 0x41, 0xF6, 0xC7, 0x10]),
    ("which side it is on", 0x224_6AFD, &[0x48, 0x8B, 0x80, 0x98, 0x11, 0, 0, 0x31, 0xC9, 0x83, 0xE0, 0x02]),
    ("the gear", 0x83_E914, &[0x8B, 0x88, 0xD4, 0, 0, 0, 0x89, 0x4E, 0x18, 0x8B, 0xA8, 0xF8, 0, 0, 0]),
    ("the gear before", 0xF9_1196, &[0x3B, 0x88, 0xDC, 0, 0, 0]),
];

/// Most wheels a vehicle has.
pub(super) const MOST: usize = 16;
/// A bicycle's kind: it has effects of the title's own.
const BICYCLE: u8 = 8;

/// One wheel. (Speeds in m/s, forwards.)
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Wheel {
    pub(super) driven: bool,
    pub(super) left: bool,
    pub(super) touches: bool,
    /// The title's anti-lock holds its brake back just now.
    pub(super) anti_lock: bool,
    /// The speed of its tread, and of the road under it.
    pub(super) rolling: f32,
    pub(super) road: f32,
    /// Slip along the way it goes: above 0 it spins, below 0 it brakes (-1: it stands still).
    pub(super) slip: f32,
    /// That slip is what the two speeds give: not an old or an odd reading.
    pub(super) sound: bool,
    /// How far its spring is pressed, in metres.
    pub(super) spring: f32,
}

/// A car at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Car {
    /// The title's number for it.
    pub(super) number: u32,
    /// Its speed in the world, and forwards, m/s.
    pub(super) velocity: [f32; 3],
    pub(super) forward: f32,
    /// The gear that is in, 1 the first (0 and less: none, or backwards), the one wanted, and how many there are. None: it has no gearbox.
    pub(super) gear: Option<[i32; 3]>,
    pub(super) wheels: [Wheel; MOST],
    pub(super) count: usize,
}

impl Car {
    pub(super) fn wheels(&self) -> &[Wheel] {
        &self.wheels[..self.count]
    }
}

/// The first place that does not hold what it should.
pub(super) fn other_code(image: impl Fn(usize, usize) -> Option<Vec<u8>>) -> Option<String> {
    let calls = CALLS.iter().find_map(|&(what, at, to)| {
        let is = image(at, 5).unwrap_or_default();
        let called = is.strip_prefix(&[0xE8]).and_then(|far| Some((at + 5).wrapping_add_signed(i32::from_le_bytes(far.try_into().ok()?) as isize)));
        (called != Some(to)).then(|| format!("{what} is asked for at +{at:#x} of {called:x?}, not of +{to:#x}"))
    });
    calls.or_else(|| {
        READS.iter().find_map(|&(what, at, want)| {
            let is = image(at, want.len());
            (is.as_deref() != Some(want)).then(|| format!("{what} is read at +{at:#x} by {is:02x?}, not by {want:02x?}"))
        })
    })
}

/// Copies our own memory; false where there is none.
fn copy(at: u64, to: &mut [u8]) -> bool {
    let mut got = 0;
    // SAFETY: into `to`; a wrong address only fails.
    let there = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, to.as_mut_ptr().cast(), to.len(), &mut got) };
    there != 0 && got == to.len()
}

fn word(of: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([of[at], of[at + 1], of[at + 2], of[at + 3]])
}

fn number(of: &[u8], at: usize) -> f32 {
    f32::from_bits(word(of, at))
}

fn pointer(of: &[u8], at: usize) -> u64 {
    u64::from(word(of, at)) | u64::from(word(of, at + 4)) << 32
}

/// As much of a wheel as is looked at.
const WHEEL: usize = 0x1294;

/// A wheel of `vehicle` from its bytes; none: it is another's, or a number is out of bounds.
fn wheel(of: &[u8; WHEEL], at: u64, vehicle: u64) -> Option<Wheel> {
    // (Its motion is a part of its own, which it points to.)
    if pointer(of, 0x1160) & !15 != vehicle || pointer(of, 0x1188) != at {
        return None;
    }
    let (turns, size, touches, flags) = (number(of, 0x14), number(of, 0x1290), word(of, 0xA0), word(of, 0x1198));
    let (along, road, spring) = (number(of, 0xB64), number(of, 0xB94), number(of, 0x84));
    if ![turns, size, along, road, spring].iter().all(|v| v.is_finite())
        || !(0.1..=3.0).contains(&size)
        || turns.abs() > 1000.0
        || along.abs() > 10.001
        || road.abs() > 300.0
        || spring.abs() > 5.0
        || touches > 16
    {
        return None;
    }
    let rolling = turns * size;
    let expected = ((rolling - road) / road.abs().max(0.3)).clamp(-10.0, 10.0);
    let way = 1.0f32.copysign(if road.abs() > 0.3 { road } else { rolling });
    Some(Wheel {
        driven: flags & 0x10 != 0,
        left: flags & 2 != 0,
        touches: touches != 0,
        anti_lock: word(of, 0x60) != 0,
        rolling,
        road,
        slip: along * way,
        sound: (along - expected).abs() <= 0.08 + 0.15 * along.abs(),
        spring,
    })
}

/// The gear that is in, the one wanted and how many there are, from the gearbox's bytes.
fn gear(of: &[u8; 0xFC]) -> Option<[i32; 3]> {
    let [wanted, is, first, count] = [0xD4, 0xDC, 0xF8, 0xE4].map(|at| word(of, at) as i32);
    ([wanted, is, first].iter().all(|n| (0..=32).contains(n)) && (1..=32).contains(&count)).then(|| [is - first + 1, wanted - first + 1, count])
}

#[repr(C, align(16))]
struct Vector([f32; 4]);

/// The car `vehicle` now. None: it is no car, it has no wheels, or something of it is not as it should be.
///
/// # Safety
/// The program of our build is mapped at `base` and is what [`other_code`] compared it with; on the title's thread, where it looks at this vehicle itself.
pub(super) unsafe fn read(base: usize, vehicle: usize) -> Option<Car> {
    let mut head = [0; 0xFC];
    if vehicle == 0 || !copy(vehicle as u64, &mut head) || head[0xFA] == BICYCLE {
        return None;
    }
    let mut car = Car { number: word(&head, 0x9C), ..Car::default() };
    // SAFETY: functions of the title's with these arguments, asked where it asks them itself.
    let part = |which: usize| unsafe { std::mem::transmute::<usize, extern "system" fn(u32) -> usize>(base + which) }(car.number);
    let (wheels, physics) = (part(WHEELS) as u64, part(PHYSICS));
    let mut of = [0; 0xA0];
    if wheels == 0 || physics == 0 || !copy(wheels, &mut of) {
        return None;
    }
    car.count = word(&of, 0x94) as usize;
    if pointer(&of, 0) != base as u64 + WHEELS_TABLE || pointer(&of, 8) & !15 != vehicle as u64 || !(1..=MOST).contains(&car.count) {
        return None;
    }
    let mut list = [0; 8 * MOST];
    if !copy(pointer(&of, 0x98), &mut list[..8 * car.count]) {
        return None;
    }
    let mut bytes = [0; WHEEL];
    for i in 0..car.count {
        let at = pointer(&list, 8 * i);
        // (A place without a wheel is no wheel, for the title too.)
        if at != 0 {
            car.wheels[i] = copy(at, &mut bytes).then(|| wheel(&bytes, at, vehicle as u64)).flatten()?;
        }
    }
    let mut speed = Vector([0.0; 4]);
    // SAFETY: as above; the vector is as the title's own are.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize, *mut Vector)>(base + VELOCITY)(physics, &mut speed) };
    let Vector([x, y, z, _]) = speed;
    car.velocity = [x, y, z];
    car.forward = [x, y, z].iter().zip([0x50, 0x54, 0x58]).map(|(v, at)| v * number(&head, at)).sum();
    if ![x, y, z, car.forward].iter().all(|v| v.abs() < 1000.0) {
        return None;
    }
    let gearbox = part(GEARBOX) as u64;
    let mut of = [0; 0xFC];
    car.gear = (gearbox != 0 && copy(gearbox, &mut of)).then(|| gear(&of)).flatten();
    Some(car)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// An image that holds what the two tables say.
    pub(crate) fn good(at: usize, len: usize) -> Option<Vec<u8>> {
        if let Some(&(_, _, to)) = CALLS.iter().find(|c| c.1 == at) {
            return Some([&[0xE8][..], &((to as i64 - (at + 5) as i64) as i32).to_le_bytes()].concat());
        }
        READS.iter().find(|r| r.1 == at).map(|r| r.2[..len].to_vec())
    }

    /// A car of the title's as it lies in memory: itself, its parts and its wheels, each a room of its own.
    pub(crate) struct Fake {
        pub(crate) vehicle: Box<Aligned<0x100>>,
        pub(crate) wheels: Box<Aligned<0x400>>,
        pub(crate) gearbox: Box<Aligned<0x200>>,
        pub(crate) list: Vec<u64>,
        pub(crate) each: Vec<Box<Aligned<0x1400>>>,
    }

    #[repr(C, align(16))]
    pub(crate) struct Aligned<const N: usize>(pub(crate) [u8; N]);

    impl<const N: usize> Aligned<N> {
        fn new() -> Box<Self> {
            Box::new(Self([0; N]))
        }

        pub(crate) fn at(&self) -> u64 {
            self.0.as_ptr() as u64
        }

        pub(crate) fn put<const M: usize>(&mut self, at: usize, bytes: [u8; M]) {
            self.0[at..at + M].copy_from_slice(&bytes);
        }
    }

    impl Fake {
        /// Four wheels of 0.35 m, the hind ones driven, the first and third on the left; the third gear of six; it goes north.
        pub(crate) fn new(base: u64, number: u32) -> Self {
            let (mut vehicle, mut wheels, mut gearbox) = (Aligned::new(), Aligned::new(), Aligned::new());
            vehicle.put(0x9C, number.to_le_bytes());
            vehicle.put(0x54, 1.0f32.to_le_bytes());
            let each: Vec<_> = (0..4)
                .map(|i| {
                    let mut wheel: Box<Aligned<0x1400>> = Aligned::new();
                    let flags = if i < 2 { 0u32 } else { 0x14 } | if i % 2 == 0 { 2 } else { 0 };
                    wheel.put(0x1160, vehicle.at().to_le_bytes());
                    wheel.put(0x1188, wheel.at().to_le_bytes());
                    wheel.put(0x1198, flags.to_le_bytes());
                    wheel.put(0x1290, 0.35f32.to_le_bytes());
                    wheel.put(0xA0, 1u32.to_le_bytes());
                    wheel
                })
                .collect();
            let list: Vec<_> = each.iter().map(|w| w.at()).collect();
            wheels.put(0, (base + WHEELS_TABLE).to_le_bytes());
            wheels.put(8, vehicle.at().to_le_bytes());
            wheels.put(0x94, 4u32.to_le_bytes());
            wheels.put(0x98, (list.as_ptr() as u64).to_le_bytes());
            // (The first forwards has the number 1.)
            for (at, n) in [(0xD4, 3u32), (0xDC, 3), (0xF8, 1), (0xE4, 6)] {
                gearbox.put(at, n.to_le_bytes());
            }
            Self { vehicle, wheels, gearbox, list, each }
        }

        /// The tread of a wheel goes at `rolling` over a road that goes by at `road`.
        pub(crate) fn turns(&mut self, wheel: usize, rolling: f32, road: f32) {
            let along = ((rolling - road) / road.abs().max(0.3)).clamp(-10.0, 10.0);
            for (at, v) in [(0x14, rolling / 0.35), (0xB64, along), (0xB94, road), (0x84, 0.08)] {
                self.each[wheel].put(at, v.to_le_bytes());
            }
        }
    }

    #[test]
    fn the_titles_code_is_known_by_what_it_calls_and_what_it_reads() {
        assert_eq!(other_code(good), None);
        assert!(other_code(|_, _| None).is_some_and(|e| e.contains("the script function for a speed")));
        let places = CALLS.iter().map(|c| (c.0, c.1)).chain(READS.iter().map(|r| (r.0, r.1)));
        for (what, place) in places {
            let off = |at: usize, len: usize| good(at, len).map(|mut b| { b[len - 1] ^= u8::from(at == place); b });
            assert!(other_code(off).is_some_and(|e| e.contains(what)), "{what}");
        }
    }

    #[test]
    fn a_wheel_is_read_from_its_bytes() {
        let mut fake = Fake::new(0, 1);
        fake.turns(2, 13.0, 10.0);
        fake.each[2].put(0x60, 4u32.to_le_bytes());
        let (at, vehicle) = (fake.list[2], fake.vehicle.at());
        let mut bytes = [0; WHEEL];
        assert!(copy(at, &mut bytes));
        let is = wheel(&bytes, at, vehicle).unwrap();
        assert!(is.driven && is.left && is.touches && is.anti_lock && is.sound, "{is:?}");
        assert!((is.rolling - 13.0).abs() < 1e-3 && is.road == 10.0 && (is.slip - 0.3).abs() < 1e-3 && is.spring == 0.08, "{is:?}");
        // Backwards what spins is above 0 as well.
        fake.turns(2, -13.0, -10.0);
        assert!(copy(at, &mut bytes));
        assert!(wheel(&bytes, at, vehicle).is_some_and(|w| w.sound && (w.slip - 0.3).abs() < 1e-3));
        // An old slip is no sound one.
        bytes[0xB64..0xB68].copy_from_slice(&5.0f32.to_le_bytes());
        assert!(wheel(&bytes, at, vehicle).is_some_and(|w| !w.sound));
        assert_eq!(wheel(&bytes, at, vehicle + 16), None, "another vehicle's");
        assert_eq!(wheel(&bytes, at + 16, vehicle), None, "no wheel");
        for (place, wrong) in [(0x14, f32::NAN), (0x1290, 50.0), (0xB64, 11.0), (0xB94, 400.0), (0x84, f32::INFINITY)] {
            let mut bytes = bytes;
            bytes[place..place + 4].copy_from_slice(&wrong.to_le_bytes());
            assert_eq!(wheel(&bytes, at, vehicle), None, "+{place:x}");
        }
    }

    #[test]
    fn a_gear_counts_from_the_first_forwards() {
        let of = |wanted: u32, is: u32, first: u32, count: u32| {
            let mut b = [0; 0xFC];
            for (at, n) in [(0xD4, wanted), (0xDC, is), (0xF8, first), (0xE4, count)] {
                b[at..at + 4].copy_from_slice(&n.to_le_bytes());
            }
            gear(&b)
        };
        assert_eq!(of(4, 3, 1, 6), Some([3, 4, 6]));
        assert_eq!(of(0, 0, 1, 6), Some([0, 0, 6]), "backwards");
        assert_eq!(of(0xFFFF_FFFF, 0, 1, 6), None);
        assert_eq!(of(1, 1, 1, 0), None);
    }

    #[test]
    fn what_is_not_there_is_not_read() {
        let mut to = [0; 16];
        assert!(!copy(0, &mut to) && !copy(0x10, &mut to) && !copy(0x7FFF_FFFF_0000, &mut to));
        // SAFETY: nothing of a program is asked before the vehicle could be read.
        assert_eq!(unsafe { read(0, 0) }, None);
        assert_eq!(unsafe { read(0, 0x7FFF_FFFF_0000) }, None);
    }
}
