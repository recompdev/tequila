//! Who asked for memory (level 3): each buffer of 64 KiB and more and each texture the card writes, as the engine makes it, with the way there through the
//! game's program. The way is a fact of its own (`made by 12`), written once however often it is gone: places from the program's beginning, the nearest first.
//!
//! A buffer's object can be made anew at the same place, for other bytes: that is one gone and one made.
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use tequila_journal::kinds::{BufferGone, BufferMade, TextureMade};
use tequila_journal::{note, wants};
use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;

use super::inside::{Inside, Part};
use crate::render::resources::{self, What};

/// Smaller ones come by the thousand, and are told of in sums ([`super::buffers`]).
const LEAST: u64 = 64 << 10;
/// Places of a way at the most.
const DEEP: usize = 40;
/// The game's code ends before this.
const CODE: usize = 0x5F4_1000;

/// Where the game's program begins.
static BASE: AtomicUsize = AtomicUsize::new(0);

struct There {
    buffer: u64,
    bytes: u64,
    since: Instant,
    by: u64,
}

/// By their objects.
static THERE: Mutex<Option<HashMap<usize, There>>> = Mutex::new(None);

pub(super) fn install(base: usize) {
    BASE.store(base, Relaxed);
}

/// The places of the game's program among these, from its beginning.
fn own(places: &[usize], base: usize) -> Vec<usize> {
    places.iter().map(|at| at.wrapping_sub(base)).filter(|at| *at < CODE).collect()
}

/// The number of the way that led here.
fn way() -> u64 {
    let _inside = Inside::of(Part::Births);
    let mut places = [std::ptr::null_mut(); DEEP];
    // SAFETY: walks this thread's own stack into the array it is given.
    let n = unsafe { RtlCaptureStackBackTrace(1, DEEP as u32, places.as_mut_ptr(), std::ptr::null_mut()) };
    let way = own(&places.map(|at| at as usize)[..usize::from(n)], BASE.load(Relaxed));
    super::burst::number("made by", super::burst::key(&way), || {
        if way.is_empty() { "nobody of the game's".into() } else { way.iter().map(|at| format!("+{at:x}")).collect::<Vec<_>>().join(" < ") }
    })
}

/// The engine has made a buffer.
pub(super) fn made(object: usize, buffer: u64, bytes: u64, what: u64) {
    if !wants::<BufferMade>() || bytes < LEAST {
        return;
    }
    let by = way();
    note!(BufferMade { buffer, bytes, what: super::buffers::group(what) as u64, bound: what, by, object: object as u64 });
    THERE.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(object, There { buffer, bytes, since: Instant::now(), by });
}

/// A buffer of so many bytes is gone, or its object is about to be another one.
pub(super) fn gone(object: usize, bytes: u64) {
    if !wants::<BufferGone>() || bytes < LEAST {
        return;
    }
    let of = THERE.lock().unwrap_or_else(PoisonError::into_inner).as_mut().and_then(|all| all.remove(&object));
    if let Some(of) = of {
        note!(BufferGone { buffer: of.buffer, bytes: of.bytes, lived: of.since.elapsed().as_nanos() as u64, by: of.by, object: object as u64 });
    }
}

/// The engine has made an object for a texture the card writes.
pub(super) fn texture(object: usize, address: u64) {
    if !wants::<TextureMade>() {
        return;
    }
    let desc = match resources::what(object) {
        Some(What::Texture { desc, .. }) => desc,
        _ => [0; 14],
    };
    note!(TextureMade {
        object: object as u64,
        address,
        by: way(),
        width: desc[4].into(),
        height: desc[6].into(),
        depth: u64::from(desc[7] & 0xffff),
        mips: u64::from(desc[7] >> 16),
        format: desc[8].into()
    });
}

/// Tequila has made the texture for it.
pub(super) fn is(object: usize, target: u32, bytes: u64, took: std::time::Duration, again: bool) {
    note!(TextureIs { target: target.into(), object: object as u64, bytes, took: took.as_nanos() as u64, again: again.into() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_way_has_only_places_of_the_game() {
        assert_eq!(own(&[0x5000, 0x1_0010, 0x1_0020, 0x1_0000 + CODE], 0x1_0000), [0x10, 0x20]);
    }

    #[test]
    fn the_same_way_has_one_number() {
        #[inline(never)]
        fn asks() -> u64 {
            way()
        }
        let all: Vec<u64> = (0..3).map(|_| asks()).collect();
        assert!(all[0] == all[1] && all[1] == all[2]);
    }
}
