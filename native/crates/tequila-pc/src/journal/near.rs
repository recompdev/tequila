//! Everything around the camera, at a mark: each thing the engine chose a mesh for, in each part of the picture it did that for (the picture itself, each
//! map of the sun's shadow, those of lamps), also if nothing about it ever changes; and each it looked at for the ray-traced scene, with what came of
//! that. On level 4, in the first frames of a burst ([`super::burst`]). What is in the picture and in no shadow, or not in the reflections, shows by itself.
//!
//! Trees and plants, whose mesh the card chooses, are told of behind the last of those frames ([`super::trees::near`]). Not in it: what has gone through
//! neither of the engine's functions we listen to, such as grass.
use std::cell::Cell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

use tequila_journal::kinds::Near;
use tequila_journal::{UNKNOWN, known, note, wants};

use super::things::{IN_THEM, LEFT_BEFORE, TOO_SMALL};
use super::{objects, sight};

/// So many frames of the engine's. (Not all it asks about comes in one: its threads are not all in the same.)
const FRAMES: u32 = 3;
/// Things it tells of at the most, each part of the picture counted by itself.
const MOST: usize = 1 << 16;

static LEFT: AtomicU32 = AtomicU32::new(0);
/// What was told already.
static TOLD: Mutex<Option<HashSet<[u64; 3]>>> = Mutex::new(None);

thread_local! {
    /// The engine's size test for the ray-traced scene is over, for what this thread tells of now.
    static AFTER: Cell<bool> = const { Cell::new(false) };
}

/// Whether everything is to be told of now.
#[inline]
pub(super) fn on() -> bool {
    LEFT.load(Relaxed) != 0
}

/// A burst begins.
pub(super) fn begins() {
    if wants::<Near>() {
        sight::tell();
        *TOLD.lock().unwrap_or_else(PoisonError::into_inner) = Some(HashSet::new());
        LEFT.store(FRAMES, Relaxed);
    }
}

/// A frame of the engine's is over.
pub(super) fn frame() {
    if on() && LEFT.fetch_sub(1, Relaxed) == 1 {
        *TOLD.lock().unwrap_or_else(PoisonError::into_inner) = None;
        super::trees::near();
    }
}

/// Whether nobody has told of that yet, and there is room.
fn first(what: [u64; 3]) -> bool {
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    told.as_mut().is_some_and(|told| told.len() < MOST && told.insert(what))
}

/// The engine chose that mesh for a thing (none: it is left out), for that part of the picture.
///
/// # Safety
/// It has just done so, on this thread; `base` is where its program is.
#[cold]
pub(super) unsafe fn chosen(base: usize, drawable: usize, object: usize, part: u32, mesh: Option<u8>) {
    let (name, mesh) = (objects::name(object), known(mesh.map(u64::from)));
    if !first([name, part.into(), mesh]) {
        return;
    }
    // SAFETY: the caller's: what `objects::tell` reads of one too, and a field every thing has.
    let (kind, around, model) = unsafe {
        let handle = ((drawable + objects::HANDLE) as *const u32).read();
        (((object + super::things::TYPE) as *const u8).read(), objects::around(base, object), objects::model_of(base, handle))
    };
    let Some(cameras) = sight::cameras().filter(|_| around.sound()) else { return };
    let (at, away) = (around.middle(), around.away(cameras[0].at));
    note!(Near {
        object: name,
        thing: kind.into(),
        view: objects::view_of(part) as u64,
        part: part.into(),
        mesh,
        distance: away.into(),
        size: cameras[0].size(around.radius(), away.max(0.1)).into(),
        x: at[0].into(),
        y: at[1].into(),
        z: at[2].into(),
        model: known(model.map(|hash| hash >> 16)),
        place: objects::place(model.unwrap_or(0), at),
    });
}

/// This thread tells of a scan's things next, before or behind the engine's size test.
pub(super) fn scans(after: bool) {
    AFTER.set(after);
}

/// One of a scan's things: of which of the engine's sorts, whether the scene for rays does without it, how large it is and how far away.
#[cold]
pub(crate) fn scanned(object: usize, sort: u32, out: bool, radius: f32, distance: f32) {
    let how = match (AFTER.get(), out) {
        (false, false) => return,
        (false, true) => LEFT_BEFORE,
        (true, false) => IN_THEM,
        (true, true) => TOO_SMALL,
    };
    let object = objects::name(object);
    // (Behind the test one that was out before it is still out, and has its word.)
    let known_out = || TOLD.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|told| told.contains(&[object, UNKNOWN, LEFT_BEFORE.into()]));
    if (how == TOO_SMALL && known_out()) || !first([object, UNKNOWN, how.into()]) {
        return;
    }
    note!(NearRays { object, sort: sort.into(), how: how.into(), distance: distance.into(), radius: radius.into() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_told_of_once_while_a_burst_begins() {
        assert!(!first([1, 2, 3]), "nobody asks");
        *TOLD.lock().unwrap() = Some(HashSet::new());
        LEFT.store(2, Relaxed);
        assert_eq!([first([1, 2, 3]), first([1, 2, 3]), first([1, 2, 4])], [true, false, true]);
        frame();
        assert!(on() && first([5, 5, 5]));
        frame();
        assert!(!on() && !first([6, 6, 6]));
    }
}
