//! When a car changes its detail. That is not chosen for each part of the picture, as with objects and people: for each car the engine works out now and
//! then how fine it is to be from here, and asks for that; and the whole model has what is loaded of it, for all cars that are alike. So a car changes
//! when that has come, or has gone. What is asked for its mesh ([`super::things`]) gives the first one there is.
//!
//! The function is the one `engine/vehicle_lod_distances.rs` tells of. What its fields mean was read from its code.
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

use larp_game::hooks::Function;
use tequila_journal::wants;

use super::inside::{Inside, Part};
use super::things;

/// `(what the car keeps about its detail)`.
const UPDATE: Function =
    Function { rva: 0x3D4_3BD0, entry: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53], rip_relative: &[] };
/// Of that: the car, with some bits of its own below; the detail its model has now, the one it is to have by its distance (nought is the finest, -1:
/// none), and that distance in metres.
const CAR: usize = 0x8;
const HAS: usize = 0x4AC;
const WANTED: usize = 0x4B0;
const DISTANCE: usize = 0x504;

type Update = unsafe extern "system" fn(usize) -> usize;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

const PLACES: usize = 1 << 11;
/// Whose place it is, and the two details it had, a byte each and a bit that says they are known.
struct Place(AtomicUsize, AtomicU32);
static TABLE: [Place; PLACES] = [const { Place(AtomicUsize::new(0), AtomicU32::new(0)) }; PLACES];

/// Listens to it, if this level has something for it.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !wants::<tequila_journal::kinds::CarDetail>() {
        return;
    }
    // SAFETY: by contract; ours takes and gives back what theirs does.
    if let Err(why) = unsafe { crate::engine::before(base, &UPDATE, updates as Update as *const () as usize, &ORIGINAL, "what chooses a car's detail") } {
        super::not_available(&format!("{why}; when a car changes its detail is not known"));
    }
}

unsafe extern "system" fn updates(keeps: usize) -> usize {
    // SAFETY: the engine's call, handed on as it is; what it was about is still there, and these are its fields.
    unsafe {
        let original: Update = std::mem::transmute(ORIGINAL.load(Acquire));
        let back = original(keeps);
        let _inside = Inside::of(Part::Things);
        let car = ((keeps + CAR) as *const usize).read() & !0xf;
        let [has, wanted] = [HAS, WANTED].map(|at| ((keeps + at) as *const i32).read());
        if let Some(had) = changed(&TABLE, keeps, [has, wanted])
            && car != 0
        {
            things::car(car, had, [has, wanted], ((keeps + DISTANCE) as *const f32).read());
        }
        back
    }
}

/// What it had and was to have before, if that is known and another.
fn changed(table: &[Place], whose: usize, now: [i32; 2]) -> Option<[i32; 2]> {
    let place = &table[((whose >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) % table.len()];
    let pack = |[has, wanted]: [i32; 2]| 1 << 16 | u32::from(has as u8) << 8 | u32::from(wanted as u8);
    // (Two cars in one place are forgotten in turn: some changes are not told of then, and none is wrong.)
    let before = place.1.swap(pack(now), Relaxed);
    let same = place.0.swap(whose, Relaxed) == whose;
    (same && before != 0 && before != pack(now)).then_some([(before >> 8) as i8 as i32, before as i8 as i32])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_another_is_told() {
        let table: Vec<Place> = (0..4).map(|_| Place(AtomicUsize::new(0), AtomicU32::new(0))).collect();
        let go = |now| changed(&table, 0x1230, now);
        assert_eq!([go([2, 1]), go([2, 1]), go([1, 1]), go([-1, 1]), go([0, 0])], [None, None, Some([2, 1]), Some([1, 1]), Some([-1, 1])]);
        // Another one in its place: nothing is known of it yet.
        let one: [Place; 1] = [Place(AtomicUsize::new(0), AtomicU32::new(0))];
        assert_eq!([changed(&one, 16, [0, 0]), changed(&one, 32, [1, 1]), changed(&one, 16, [2, 2])], [None; 3]);
    }
}
