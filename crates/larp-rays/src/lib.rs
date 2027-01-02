//! People, cars and leaves as reflected rays meet them: with more of their detail, and with holes where they have some.
//!
//! **People and cars.** They get a model for rays by how far they are from the camera, and the distances are the console's at the engine's highest level as
//! well: a person has the finest model up to 4 m, the next ones up to 8, 12 and 16, and the crudest beyond; a car 6, 12 and 24. No more than 8 people a
//! frame get one at all. Here it is 12, 24, 36 and 48 m for people, 12, 24 and 48 for cars, and 16 people. Only at the highest level of the ray-tracing
//! structures (Ultra): the lower ones are for cards that have no time for it, and stay as they are.
//!
//! **Leaves, fences, grilles.** A ray that meets a card with holes in it has to look into the card's picture, and go on where there is a hole. The engine
//! lets only nearly perfect mirrors do that: on a wet road every leaf is a solid card. Here every ray looks, and through up to 8 holes near and 4 far. The
//! numbers lie in the row of the light's level; that every ray is to look is told to the program that sends them by a bit the engine never sets ([`EVERY`];
//! `larp-shader`, `every_ray_looks`, and `shaders/replace/6d7fe7745ab9c6d8.compute.hlsl`).
//!
//! **How far away.** A car or a person is in the reflections from the moment their radius fills an angle from the camera: 2 degrees at Low, 1.5 from Medium
//! to Ultra, about 75 and 100 m for a car. All of its reflection is there at once, which one sees on a wet road. With `LARP_RT_FARTHER_OBJECTS=1` it is half
//! a degree at every level, about 300 m ([`farther`]). Native's `LARP_RT_FAR_OBJECTS` has 1 degree. It is off by default: more is in the scene for rays.
//!
//! **Safety.** None of the game's code is changed: these are variables of its own, which it writes when its settings are made anew. They are looked at now
//! and then ([`frame`]), and only where each of a group is one that is known.
//!
//! `LARP_RAY_BODIES=0`, `LARP_RAY_CUTOUTS=0`: as the engine has it. From LarpSandwich Native by MochaMishu (`engine/ray_bodies.rs`, GPL-3.0-or-later).
//! Different here: both versions share it, and a group that the engine is just writing is put right the next time.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering::Relaxed};

/// The engine's structures for rays: a pointer to the one all but the lamps' have, all of them, how many there are and how long each is.
const MAIN: usize = 0x852_7DC8;
const ALL: usize = 0x840_A500;
const COUNT: usize = 0x840_A4F4;
const LONG: usize = 0x460;
/// The numbers of one, and in them the level they are for.
const NUMBERS: usize = 0x140;
const LEVEL: usize = 0x128;
const ULTRA: u32 = 3;

/// The rows of the light's levels. The lowest has no such numbers.
const ROWS: usize = 0x6B4_D760;
const ROW: usize = 0x100;

/// Where in a group, what the engine has there, and what is there instead.
type Number = (usize, u32, u32);

const BODIES: [Number; 11] = [
    // How many people a frame.
    (0x70, 8, 16),
    // Cars.
    (0x90, 6f32.to_bits(), 12f32.to_bits()),
    (0x94, 12f32.to_bits(), 24f32.to_bits()),
    (0x98, 24f32.to_bits(), 48f32.to_bits()),
    // Other things that move in themselves.
    (0xB0, 6f32.to_bits(), 12f32.to_bits()),
    (0xB4, 16f32.to_bits(), 24f32.to_bits()),
    // People, and the steps for who is not marked.
    (0xC0, 4f32.to_bits(), 12f32.to_bits()),
    (0xC4, 8f32.to_bits(), 24f32.to_bits()),
    (0xC8, 12f32.to_bits(), 36f32.to_bits()),
    (0xCC, 16f32.to_bits(), 48f32.to_bits()),
    (0xD0, 2, 1),
];

/// The angles of what moves: of those the engine marks as near, and of the others.
const MOVING: [usize; 2] = [0x24, 0x28];
/// The engine's for them, by level, in degrees.
const ANGLES: [f32; 3] = [2.0, 1.5, 1.0];
/// The one in their place.
const FAR: f32 = 0.5;

/// Every ray looks for holes. (The program takes the count from the bits below it.)
const EVERY: u32 = 0x80;
/// Through how many holes a ray goes, far off and near: from surfaces, from what lies on them, and from what is seen through.
const CUTOUTS: [Number; 6] = [(0xC4, 1, EVERY | 3), (0xC8, 1, EVERY | 2), (0xCC, 4, EVERY | 4), (0xD0, 4, 8), (0xD4, 3, 6), (0xD8, 4, 8)];

static BASE: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// The game's program is mapped at `base`, for good, and is the build these places are of.
pub unsafe fn install(base: usize) {
    BASE.store(base, Relaxed);
}

/// # Safety
/// There is a variable of the program's at `at`, which it reads and writes whole.
unsafe fn get<T: Copy>(at: usize) -> T {
    // SAFETY: by contract.
    unsafe { (at as *const T).read_volatile() }
}

/// # Safety
/// As [`get`].
unsafe fn put(at: usize, value: u32) {
    // SAFETY: by contract.
    unsafe { (at as *mut u32).write_volatile(value) };
}

/// Makes a group ours, or the engine's. Whether it is so now: not where it holds a number that is neither.
///
/// # Safety
/// The group's numbers lie at `at`.
unsafe fn takes(at: usize, group: &[Number], ours: bool) -> bool {
    // SAFETY: by contract.
    if !group.iter().all(|n| [n.1, n.2].contains(&unsafe { get(at + n.0) })) {
        return false;
    }
    for n in group {
        let wanted = if ours { n.2 } else { n.1 };
        // SAFETY: by contract.
        unsafe {
            if get::<u32>(at + n.0) != wanted {
                put(at + n.0, wanted);
            }
        }
    }
    true
}

/// Gives cars and people the far angle, or back the one they had, which `own` keeps. Whether that is so now: not where there is an angle nobody knows.
///
/// # Safety
/// The structures' numbers lie at `at`.
unsafe fn farther(at: usize, ours: bool, own: &[AtomicU32; 2]) -> bool {
    let known = |v: u32| ANGLES.iter().any(|angle| angle.to_bits() == v);
    // SAFETY: by contract.
    let there = MOVING.map(|n| unsafe { get::<u32>(at + n) });
    if !there.iter().all(|v| known(*v) || *v == FAR.to_bits()) {
        return false;
    }
    for ((n, v), own) in MOVING.iter().zip(there).zip(own) {
        let wanted = if known(v) {
            own.store(v, Relaxed);
            if ours { FAR.to_bits() } else { v }
        } else if ours || !known(own.load(Relaxed)) {
            v
        } else {
            own.load(Relaxed)
        };
        if wanted != v {
            // SAFETY: by contract.
            unsafe { put(at + n, wanted) };
        }
    }
    true
}

/// The numbers of the structures all but the lamps have, if there are some.
///
/// # Safety
/// The program of this build is mapped at `base`.
unsafe fn structure(base: usize) -> Option<usize> {
    // SAFETY: by contract: variables of the program's; the structures lie in it as well.
    unsafe {
        let main = get::<usize>(base + MAIN).checked_sub(base + ALL)?;
        let there = main.is_multiple_of(LONG) && main / LONG < get::<u32>(base + COUNT).min(64) as usize;
        there.then_some(base + ALL + main + NUMBERS)
    }
}

/// [`structure`], if they are for the highest level.
///
/// # Safety
/// As there.
unsafe fn numbers(base: usize) -> Option<usize> {
    // SAFETY: by contract.
    unsafe { structure(base).filter(|at| get::<u32>(at + LEVEL) == ULTRA) }
}

fn wanted(said: Option<&str>) -> bool {
    !said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn asked(said: Option<&str>) -> bool {
    said.is_some_and(|v| !v.trim().is_empty() && wanted(Some(v)))
}

/// Now and then while the game runs: a few reads, and writes only where the engine has made its settings anew.
pub fn frame() {
    static WANTED: OnceLock<[bool; 2]> = OnceLock::new();
    static SAID: [Said; 3] = [const { Said(AtomicU8::new(0), AtomicU32::new(0)) }; 3];
    static FARTHER: OnceLock<bool> = OnceLock::new();
    static OWN: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
    let base = BASE.load(Relaxed);
    if base == 0 {
        return;
    }
    let [bodies, holes] = *WANTED.get_or_init(|| ["LARP_RAY_BODIES", "LARP_RAY_CUTOUTS"].map(|name| wanted(std::env::var(name).ok().as_deref())));
    let far = *FARTHER.get_or_init(|| asked(std::env::var("LARP_RT_FARTHER_OBJECTS").ok().as_deref()));
    // SAFETY: the program of this build is mapped there.
    unsafe {
        if far && let Some(at) = structure(base) {
            SAID[2].tell(farther(at, true, &OWN), "cars and people are in the reflections from half a degree on");
        }
        if bodies && let Some(at) = numbers(base) {
            SAID[0].tell(takes(at, &BODIES, true), "reflected rays meet people and cars with finer models");
        }
        if holes {
            let rows = [1, 2, 3].map(|row| takes(base + ROWS + ROW * row, &CUTOUTS, true));
            SAID[1].tell(rows == [true; 3], "every reflected ray looks for holes in leaves and fences");
        }
    }
}

/// What was said last, and how many times in a row there was a number nobody knows. (Once may be in the middle of the engine's own writing.)
struct Said(AtomicU8, AtomicU32);

impl Said {
    fn tell(&self, is: bool, what: &str) {
        const STRANGE: u32 = 40;
        if !is {
            if self.1.fetch_add(1, Relaxed) == STRANGE {
                tracing::warn!("ray tracing: the engine has other numbers than those known, so not: {what}");
            }
            return;
        }
        self.1.store(0, Relaxed);
        if self.0.swap(1, Relaxed) == 0 {
            tracing::info!("ray tracing: {what}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(memory: &[u32]) -> usize {
        memory.as_ptr().expose_provenance()
    }

    #[test]
    fn a_group_changes_only_where_all_of_it_is_known() {
        for group in [&BODIES[..], &CUTOUTS] {
            assert!(group.iter().all(|n| n.1 != n.2 && n.0 % 4 == 0));
            let memory = vec![0u32; 0x100];
            let at = at(&memory);
            // SAFETY: this test's own memory.
            unsafe {
                let all = |which: fn(&Number) -> u32| group.iter().all(|n| get::<u32>(at + n.0) == which(n));
                assert!(!takes(at, group, true) && all(|_| 0), "nothing is known of noughts");
                group.iter().for_each(|n| put(at + n.0, n.1));
                assert!(takes(at, group, true) && all(|n| n.2));
                // The engine writes its own again, and is half through.
                put(at + group[1].0, group[1].1);
                assert!(takes(at, group, true) && all(|n| n.2));
                assert!(takes(at, group, false) && all(|n| n.1));
                put(at + group[1].0, 5);
                assert!(!takes(at, group, true));
                assert_eq!((get::<u32>(at + group[0].0), get::<u32>(at + group[1].0)), (group[0].1, 5));
            }
        }
    }

    #[test]
    fn cars_and_people_come_in_from_farther_away_and_go_back_to_what_they_had() {
        let memory = vec![0u32; 0x100];
        let at = at(&memory);
        let own = [const { AtomicU32::new(0) }; 2];
        // SAFETY: this test's own memory.
        unsafe {
            let both = |v: [f32; 2]| MOVING.iter().zip(v).for_each(|(n, v)| put(at + n, v.to_bits()));
            let are = || MOVING.map(|n| f32::from_bits(get(at + n)));
            assert!(!farther(at, true, &own) && are() == [0.0; 2], "nothing is known of noughts");
            // Every level's, and the fifth's, which Native's own switch has for all.
            for angle in [2.0, 1.5, 1.0] {
                both([angle; 2]);
                assert!(farther(at, false, &own) && are() == [angle; 2], "off: the engine's");
                assert!(farther(at, true, &own) && are() == [FAR; 2]);
                assert!(farther(at, true, &own) && are() == [FAR; 2], "once more changes nothing");
                assert!(farther(at, false, &own) && are() == [angle; 2], "and back");
            }
            // The engine writes another level's while ours are there, and is half through.
            both([2.0; 2]);
            assert!(farther(at, true, &own));
            put(at + MOVING[0], 1.5f32.to_bits());
            assert!(farther(at, true, &own) && are() == [FAR; 2]);
            assert!(farther(at, false, &own) && are() == [1.5, 2.0]);
            // What nobody knows stays, and so does the other then.
            both([1.5, 0.7]);
            assert!(!farther(at, true, &own) && are() == [1.5, 0.7]);
            assert_eq!((0..0x100).filter(|i| ![0x24, 0x28].contains(&(i * 4))).map(|i| get::<u32>(at + i * 4)).max(), Some(0));
        }
    }

    #[test]
    fn farther_objects_are_only_for_who_asks() {
        assert!(!asked(None) && !asked(Some("")) && !asked(Some("0")) && !asked(Some("off")));
        assert!(asked(Some("1")) && asked(Some(" On ")) && asked(Some("true")));
    }

    #[test]
    fn only_the_highest_level_has_finer_models() {
        let mut memory = vec![0u64; (MAIN + 0x100) / 8];
        let base = memory.as_mut_ptr().expose_provenance();
        // SAFETY: this test's own memory, as long as the program up to there.
        unsafe {
            assert_eq!(numbers(base), None, "before there are structures");
            let second = base + ALL + LONG;
            ((base + MAIN) as *mut usize).write(second);
            put(second + NUMBERS + LEVEL, ULTRA);
            put(base + COUNT, 1);
            assert_eq!(numbers(base), None, "more than there are");
            put(base + COUNT, 2);
            assert_eq!(numbers(base), Some(second + NUMBERS));
            for lower in [0, 1, 2, 4] {
                put(second + NUMBERS + LEVEL, lower);
                assert_eq!(numbers(base), None, "level {lower}");
                assert_eq!(structure(base), Some(second + NUMBERS), "the distances are there at each");
            }
            ((base + MAIN) as *mut usize).write(second + 8);
            put(second + NUMBERS + LEVEL, ULTRA);
            assert_eq!(numbers(base), None, "no structure begins there");
        }
    }

    #[test]
    fn the_player_can_turn_each_off() {
        assert!(wanted(None) && wanted(Some("1")) && wanted(Some("")));
        assert!(!wanted(Some("0")) && !wanted(Some(" Off ")) && !wanted(Some("false")));
    }
}
