//! What there is of the world: the engine's pools of things, and how full it wants its streets.
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

use tequila_journal::{note, wants};

/// What the numbers of the engine's types are. (Two are known for sure.)
pub(super) const THINGS: [&str; 15] =
    ["type 0", "type 1", "vehicles", "people", "type 4", "type 5", "type 6", "type 7", "type 8", "type 9", "type 10", "type 11", "type 12", "type 13", "type 14"];
pub(super) const VEHICLE: u8 = 2;
pub(super) const PERSON: u8 = 3;

/// Where the engine has the address of the pool of each type, and a place in its code that names it: the last four bytes of an instruction, which count from
/// behind it. If one of these is not so, it is another build, and nothing of this is read.
const POOLS: [(u8, usize, usize); 12] = [
    (1, 0xA9E_C938, 0x205_596B),
    (VEHICLE, 0xABB_E8C8, 0x100_5F83),
    (PERSON, 0xABB_6918, 0x4_0526),
    (4, 0xABB_E2E8, 0x102_5704),
    (5, 0x9AA_E580, 0x141_DC0C),
    (6, 0x9E5_8198, 0x12F_CC2B),
    (8, 0x997_4A98, 0x21C_0CF5),
    (9, 0xA9E_C958, 0x128_0BBD),
    (10, 0xA9E_C960, 0x12C_E133),
    (12, 0xA9E_C948, 0x104_41B3),
    (13, 0xA9E_C950, 0x21C_08B0),
    (14, 0x997_4AA8, 0x21C_0D4D),
];
/// In a pool: how many places there are, how many are in use, a word for each place, and the bits all of which are set in the word of one that is taken.
const PLACES: usize = 0xC;
const USED: usize = 0x10;
const WORDS: usize = 0x28;
const TAKEN: usize = 0x30;
/// And where the first one is (at its beginning), how far apart they lie, and in the word what tells a thing from the one that was in its place before.
/// (The number at +0x9C of a thing is none of these: it says to what it belongs.)
const APART: usize = 8;
const ITS_OWN: u32 = 0x7FE_0000;
/// How many people the engine wants now, and a place in its code that names that.
const WANTED: (usize, usize) = (0x927_F9AC, 0x143_777F);

static BASE: AtomicUsize = AtomicUsize::new(0);

/// Whether the instruction that ends with the four bytes at `at` names what is at `to`.
///
/// # Safety
/// The program of this build is mapped at `base`.
unsafe fn names(base: usize, at: usize, to: usize) -> bool {
    // SAFETY: the caller's; it is within the program's code.
    let way = unsafe { ((base + at) as *const i32).read_unaligned() };
    (at + 4).wrapping_add_signed(way as isize) == to
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    use tequila_journal::kinds::{Streets, ThingChange, ThingsThere};
    if wants::<Streets>() {
        crate::engine::crowds::tap::listens();
    }
    if !wants::<ThingsThere>() && !wants::<ThingChange>() {
        return;
    }
    // SAFETY: the caller's.
    let all = POOLS.iter().map(|&(_, to, at)| (at, to)).chain([(WANTED.1, WANTED.0)]).all(|(at, to)| unsafe { names(base, at, to) });
    if all {
        BASE.store(base, Release);
    } else {
        super::not_available("the pools of cars, people and other things are not where this build has them; they are not counted");
    }
}

/// How many things there are in a pool, and how many it has places for. None: the engine has not made it yet.
///
/// # Safety
/// At `pool` the engine has the address of one of its pools, or nought.
unsafe fn filled(pool: usize) -> Option<(u32, u32)> {
    // SAFETY: the caller's; a pool is made once and stays.
    unsafe {
        let pool = (*(pool as *const AtomicUsize)).load(Acquire);
        let at = |field: usize| (*((pool + field) as *const AtomicU32)).load(Relaxed);
        (pool != 0).then(|| (at(USED), at(PLACES)))
    }
}

/// What stands for the place of the thing at that address, as the engine finds it itself: the same for as long as it is that thing. None: it is not in this pool.
///
/// # Safety
/// As [`filled`].
unsafe fn word_at(pool: usize, object: usize) -> Option<u32> {
    // SAFETY: the caller's; there is a word for each of its places.
    unsafe {
        let pool = (*(pool as *const AtomicUsize)).load(Acquire);
        if pool == 0 {
            return None;
        }
        let at = |field: usize| (*((pool + field) as *const AtomicU32)).load(Relaxed);
        let (first, words) = ((pool as *const usize).read(), ((pool + WORDS) as *const usize).read());
        let (off, apart) = (object.checked_sub(first)?, at(APART) as usize);
        if first == 0 || words == 0 || apart == 0 || off % apart != 0 || off / apart >= at(PLACES) as usize {
            return None;
        }
        let word = (*((words + off / apart * 4) as *const AtomicU32)).load(Relaxed);
        Some(word & (at(TAKEN) | ITS_OWN))
    }
}

/// The same for a thing of that type of the engine's. If it is another one later, the engine has taken the thing away. None: nobody knows.
pub(super) fn word_of(kind: u8, object: usize) -> Option<u32> {
    let base = BASE.load(Acquire);
    let (_, pool, _) = POOLS.iter().find(|p| p.0 == kind).filter(|_| base != 0)?;
    // SAFETY: the base `install` has looked at.
    unsafe { word_at(base + pool, object) }
}

pub(super) fn sample() {
    let [full, named] = crate::engine::object_room::full();
    if let Some((in_full, places)) = full {
        let (by_name, places_by_name) = named.map_or([tequila_journal::UNKNOWN; 2].into(), |(now, of)| (now.into(), of.into()));
        note!(Objects { in_full: in_full.into(), places: places.into(), by_name, places_by_name });
    }
    let base = BASE.load(Acquire);
    if base == 0 {
        return;
    }
    for (thing, pool, _) in POOLS {
        // SAFETY: the base `install` has looked at.
        if let Some((there, places)) = unsafe { filled(base + pool) } {
            note!(ThingsThere { thing: thing.into(), there: there.into(), places: places.into() });
        }
    }
    // SAFETY: as above: a number of the engine's own.
    let wanted = unsafe { (*((base + WANTED.0) as *const AtomicU32)).load(Relaxed) };
    let [most_people, people, busy_people, cars, parked] = crate::engine::crowds::tap::last().map(|n| f64::from(n) * 100.0);
    // (Less than none, for a moment: it counts down from what it has.)
    note!(Streets { people_wanted: tequila_journal::known(u64::try_from(wanted as i32).ok()), most_people, people, busy_people, cars, parked });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_says_what_is_there() {
        // Four places: free, taken by the third that had it, free again after the fifth, taken by the first.
        let words = [0u32, 1 << 31 | 3 << 17 | 9, 5 << 17, 1 << 31 | 1 << 17];
        let mut pool = [0u32; 16];
        (pool[PLACES / 4], pool[USED / 4], pool[TAKEN / 4]) = (4, 2, 1 << 31);
        // (They lie from 0x1000 on, 16 bytes apart.)
        (pool[0], pool[APART / 4]) = (0x1000, 16);
        let at = words.as_ptr() as usize as u64;
        (pool[WORDS / 4], pool[WORDS / 4 + 1]) = (at as u32, (at >> 32) as u32);
        #[repr(align(8))]
        struct Pool([u32; 16]);
        let pool = Pool(pool);
        let (none, there) = (0usize, pool.0.as_ptr() as usize);
        // SAFETY: a pool as the engine has it, and none.
        unsafe {
            assert_eq!([filled(&raw const none as usize), filled(&raw const there as usize)], [None, Some((2, 4))]);
            let is = |object| word_at(&raw const there as usize, object);
            assert_eq!([is(0x1000), is(0x1010), is(0x1020), is(0x1030)], [Some(0), Some(1 << 31 | 3 << 17), Some(5 << 17), Some(1 << 31 | 1 << 17)]);
            // Before them, behind them, in the middle of one; and no pool.
            assert_eq!([is(0xff0), is(0x1040), is(0x1018), word_at(&raw const none as usize, 0x1000)], [None; 4]);
        }
    }

    #[test]
    fn code_names_a_place_from_behind_itself() {
        let code = [0x48u8, 0x8B, 0x05, 0xF9, 0, 0, 0, 0x90];
        let base = code.as_ptr() as usize;
        // SAFETY: the bytes above.
        assert!(unsafe { names(base, 3, 0x100) && !names(base, 3, 0x101) });
    }
}
