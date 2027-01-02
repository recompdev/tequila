//! The lamps of a frame have their shadow maps in one row: first those of the large tier, then the middle one's,
//! then the small one's (2, 10 and 8 as the game is set up). The title counts a tier's lamps and gives each the
//! place `end of the tier - its number`. The larger tiers turn a lamp away when they are full. The smallest need
//! not: its ninth lamp gets the place before its first, which is the one the first middle lamp already has. Both are
//! drawn into that map and both read it, so one of them has the other's shadows.
//!
//! A lamp past the end of the smallest tier now takes the next tier's maps from the far end, where the last ones to
//! be given out are. With the 17 lamps a frame has at most, the two ends do not meet. Every other lamp keeps its
//! map. `LARP_FIX_LAMP_MAPS=0` turns it off.
//!
//! Two places work it out. Each asks one function for the tier's count and takes that from the tier's end, so what
//! that function answers them is all that changes.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::edits::{Edit, How, apply, branches, keep, names};
use crate::engine::title_code::{Site, to_say};
use crate::title::get;

/// `mov ecx, r12d; mov r15d, eax; call count`, then `sub r15d, eax`.
const LAMP: Site = Site { at: 0x151_99D7, bytes: &[0x44, 0x89, 0xE1, 0x41, 0x89, 0xC7, 0xE8, 0xFE, 0xB5, 0xAA, 0x03] };
const LAMP_TAKES: Site = Site { at: 0x151_99E2, bytes: &[0x41, 0x29, 0xC7] };
/// `mov ecx, ebx; add r14, rax; call count`, then `sub ebp, eax`.
const EXTRA: Site = Site { at: 0x328_185F, bytes: &[0x89, 0xD9, 0x49, 0x01, 0xC6, 0xE8, 0x77, 0x37, 0xD4, 0x01] };
const EXTRA_TAKES: Site = Site { at: 0x328_1869, bytes: &[0x29, 0xC5] };
/// `movzx eax, cl; lea rdx, [counts]; mov eax, [rdx+rax*4]; ret`.
const COUNT: Site = Site {
    at: 0x4FC_4FE0,
    bytes: &[0x0F, 0xB6, 0xC1, 0x48, 0x8D, 0x15, 0xB6, 0x6C, 0x4D, 0x03, 0x8B, 0x04, 0x82, 0xC3],
};
/// `cmp word [maps], 0; setne al; ret`: whether there is a tier below the small one.
const LOWEST: Site =
    Site { at: 0x4FC_5000, bytes: &[0x66, 0x83, 0x3D, 0xF0, 0x09, 0x4E, 0x03, 0, 0x0F, 0x95, 0xC0, 0xC3] };

/// How many maps each tier has, from the smallest on.
const MAPS: usize = names(LOWEST.at, LOWEST.bytes, 3, 1);

static BASE: AtomicUsize = AtomicUsize::new(0);
static MOVED: AtomicU64 = AtomicU64::new(0);

/// What to take from the end of `tier` for its lamp number `n`.
fn number(tier: u8, n: u32, maps: [u16; 4]) -> u32 {
    let lowest = usize::from(maps[0] == 0);
    let [own, next] = [maps[lowest], maps[lowest + 1]].map(u32::from);
    if usize::from(tier) != lowest || n <= own {
        return n;
    }
    match n - own - 1 {
        // The place wanted is the next tier's start and `past`; the end is that start, `next` and `own`.
        past if past < next => own + next - past,
        // More than both tiers hold: nowhere is free, so it is the title's place.
        _ => n,
    }
}

extern "system" fn count(tier: u8) -> u32 {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the title's function and its table, compared before, on the thread that gives the lamps their maps.
    let (n, maps) = unsafe {
        let count: extern "system" fn(u8) -> u32 = std::mem::transmute(base + COUNT.at);
        (count(tier), get::<[u16; 4]>(base + MAPS))
    };
    let ours = number(tier, n, maps);
    if ours != n {
        let moved = MOVED.fetch_add(1, Ordering::Relaxed) + 1;
        if to_say(moved) {
            tracing::info!(moved, n, "lamp maps: a small lamp too many got a map of its own");
        }
    }
    ours
}

pub(super) fn sites() -> Vec<&'static Site> {
    vec![&LAMP, &LAMP_TAKES, &EXTRA, &EXTRA_TAKES, &COUNT, &LOWEST]
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    const { assert!(branches(&LAMP) == COUNT.at && branches(&EXTRA) == COUNT.at) };
    BASE.store(base, Ordering::Relaxed);
    let call = |site| Edit { site, how: How::Call(count as *const () as usize) };
    let edits = [keep(&LAMP_TAKES), keep(&EXTRA_TAKES), keep(&COUNT), keep(&LOWEST), call(&LAMP), call(&EXTRA)];
    // SAFETY: by contract; `count` has the signature of the function both call.
    unsafe { apply(base, &edits) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    /// The places of every lamp when the tiers have so many, as the title works them out from `number`.
    fn places(lamps: [u32; 4], maps: [u16; 4], number: impl Fn(u8, u32, [u16; 4]) -> u32) -> Vec<u32> {
        let mut places = Vec::new();
        for tier in 0..4 {
            let end: u32 = maps[tier..].iter().map(|&m| u32::from(m)).sum();
            places.extend((1..=lamps[tier]).map(|n| end - number(tier as u8, n, maps)));
        }
        places
    }

    fn apart(places: &[u32]) -> bool {
        places.iter().enumerate().all(|(i, p)| !places[..i].contains(p))
    }

    /// The three tiers the game has, small, middle and large, and the most lamps of a frame.
    const MAPS_NOW: [u16; 4] = [0, 8, 10, 2];
    const MOST: u32 = 17;

    #[test]
    fn no_two_lamps_of_a_frame_share_a_map() {
        let mut shared_before = 0;
        for large in 0..=2 {
            for middle in 0..=10 {
                for small in 0..=MOST - large - middle {
                    let lamps = [0, small, middle, large];
                    let ours = places(lamps, MAPS_NOW, number);
                    assert!(apart(&ours) && ours.iter().all(|&p| p < 20), "{lamps:?}: {ours:?}");
                    shared_before += u32::from(!apart(&places(lamps, MAPS_NOW, |_, n, _| n)));
                }
            }
        }
        assert!(shared_before > 0, "the title's own places meet");
    }

    #[test]
    fn a_lamp_within_its_tier_keeps_its_map() {
        for (tier, most) in [(1, 8), (2, 10), (3, 2)] {
            for n in 1..=most {
                assert_eq!(number(tier, n, MAPS_NOW), n);
            }
        }
        // The larger tiers turn lamps away themselves.
        assert_eq!((number(2, 11, MAPS_NOW), number(3, 3, MAPS_NOW)), (11, 3));
    }

    #[test]
    fn the_first_too_many_takes_the_far_end_of_the_next_tier() {
        let place = |n| 20 - number(1, n, MAPS_NOW);
        assert_eq!([8, 9, 10, 18].map(place), [12, 2, 3, 11]);
        assert_eq!(number(1, 19, MAPS_NOW), 19, "nowhere left");
        // With a tier below the small one, that one overflows, and the small one does not.
        let four = [4, 4, 4, 2];
        assert_eq!(14 - number(0, 5, four), 6);
        assert_eq!(number(1, 5, four), 5);
    }

    /// The title's function for the count and both calls, run with a tier's count and maps.
    #[test]
    fn both_calls_give_the_number_that_leads_to_the_place() {
        let image = Image::new(&sites());
        let counts = names(COUNT.at, COUNT.bytes, 6, 0);
        image.write(counts, &[0; 16]);
        image.write(MAPS, &MAPS_NOW.map(u16::to_le_bytes).concat());
        // SAFETY: the test's own image, of which nothing runs yet.
        unsafe { place(image.base) }.unwrap();
        for site in [&LAMP, &EXTRA] {
            let now = image.read(site.at, site.bytes.len());
            let way = names(site.at, &now, now.len() - 4, 0);
            assert_ne!(way, COUNT.at, "+{:#x} asks ours", site.at);
            // SAFETY: what the call now leads to.
            let asked: extern "system" fn(u8) -> u32 = unsafe { std::mem::transmute(image.base.wrapping_add(way)) };
            for (n, ours) in [(1u32, 1), (8, 8), (9, 18), (17, 10)] {
                image.write(counts + 4, &n.to_le_bytes());
                assert_eq!(asked(1), ours);
            }
        }
    }
}
