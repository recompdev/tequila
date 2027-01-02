//! The places in the title that Max Ray Tracing ([`super::raw`]) changes, once, before any of it runs: its reflections are traced at the size that is
//! drawn, every ray of them, and neither made larger nor smoothed over the screen. Every place is looked at before any is changed; if one is not what
//! it should be, none is.
//!
//! From Tequila's `crates/larp-hle/src/rrtitle.rs`, after larp-more-better v0.8.1 (Beer, GPL-3.0-or-later).

struct Site {
    what: &'static str,
    at: usize,
    has: &'static [u8],
    gets: &'static [u8],
}

/// How often each side of the solid things', the water's and the glass's reflections is halved: once.
const HALVED: &[u8] = &[1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
const WHOLE: &[u8] = &[0; 12];

/// (The first three are changed for `LARP_TITLE_DENOISERS=0` as well, [`super::rr::filters_off`]: they may be done already.)
const SITES: [Site; 8] = [
    Site { what: "its reflections are not made larger", at: 0x015E_B674, has: &[0x0f, 0x97, 0x05, 0xdd, 0x28, 0x56, 0x05], gets: &[0xc6, 0x05, 0xdd, 0x28, 0x56, 0x05, 0x00] },
    Site { what: "nor smoothed", at: 0x01EE_D726, has: &[0x8b, 0x8d, 0x38, 0x01, 0x00, 0x00], gets: &[0x31, 0xc9, 0x0f, 0x1f, 0x40, 0x00] },
    Site { what: "nothing of the frames before is kept", at: 0x0022_AF09, has: &[0x0f, 0x84, 0x03, 0x01, 0x00, 0x00], gets: &[0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00] },
    Site { what: "low reflections at the size that is drawn", at: 0x06B4_D780, has: HALVED, gets: WHOLE },
    Site { what: "medium reflections at the size that is drawn", at: 0x06B4_D880, has: HALVED, gets: WHOLE },
    Site { what: "high reflections at the size that is drawn", at: 0x06B4_D980, has: HALVED, gets: WHOLE },
    Site { what: "every ray is traced, none looked for in the picture first", at: 0x0359_2879, has: &[0x0f, 0x93, 0xc0], gets: &[0xb0, 0x00, 0x90] },
    // Where a ray hit something that is on the screen, its program takes the light from the picture before, with this chance (row 47 of its constants).
    // The engine has it grow from 0 to 1 over the frames since a cut, and the third place makes every frame one: nothing was ever taken, so lamps,
    // signs and panes were mirrored without their own light. It stores the 1 that lies in xmm3 there. What is not in the picture before any more, as
    // behind a cut, the program finds out by its depth.
    Site { what: "what a ray hits on the screen has its light from there", at: 0x0022_B003, has: &[0xc5, 0xfa, 0x11, 0x05, 0xf5, 0x31, 0x54, 0x08], gets: &[0xc5, 0xfa, 0x11, 0x1d, 0xf5, 0x31, 0x54, 0x08] },
];

/// Why the title is not changed.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refused {
    /// It is as it was.
    AsItWas(String),
    /// Some of it is changed and does not go back: it must not be started.
    InPart(String),
}

/// Changes all of [`SITES`], or none.
///
/// # Safety
/// The program of the build all of this is for is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn change(base: usize) -> Result<(), Refused> {
    // SAFETY: by contract; what is at each place is compared by the loader once more.
    unsafe { change_with(base, &SITES, |at, has, gets| larp_loader::patch(at, has, gets).map_err(|e| e.to_string())) }
}

/// # Safety
/// All of `sites` can be read at `base`.
unsafe fn change_with(base: usize, sites: &[Site], mut patch: impl FnMut(usize, &[u8], &[u8]) -> Result<(), String>) -> Result<(), Refused> {
    // SAFETY: by contract.
    let there = |s: &Site| unsafe { std::slice::from_raw_parts((base + s.at) as *const u8, s.has.len()) };
    if let Some(other) = sites.iter().find(|s| there(s) != s.has && there(s) != s.gets) {
        return Err(Refused::AsItWas(format!("the engine has other bytes at +{:#x} ({}): {:02x?}", other.at, other.what, there(other))));
    }
    let to_do: Vec<&Site> = sites.iter().filter(|s| there(s) == s.has).collect();
    for (n, site) in to_do.iter().enumerate() {
        let Err(why) = patch(base + site.at, site.has, site.gets) else { continue };
        for done in to_do[..n].iter().rev() {
            if let Err(e) = patch(base + done.at, done.gets, done.has) {
                return Err(Refused::InPart(format!("{} at +{:#x}: {why}; and +{:#x} does not go back: {e}", site.what, site.at, done.at)));
            }
        }
        return Err(Refused::AsItWas(format!("{} at +{:#x}: {why}", site.what, site.at)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program with only two places, and the first bytes of it.
    const TWO: [Site; 2] = [Site { what: "one", at: 1, has: &[1, 2], gets: &[7, 8] }, Site { what: "other", at: 4, has: &[3], gets: &[9] }];

    fn does(memory: &mut [u8], fails_at: &[usize]) -> Result<(), Refused> {
        let (base, mut call) = (memory.as_mut_ptr() as usize, 0);
        let patch = |at: usize, has: &[u8], gets: &[u8]| {
            call += 1;
            // SAFETY: inside `memory`.
            let there = unsafe { std::slice::from_raw_parts_mut(at as *mut u8, has.len()) };
            assert_eq!(there, has);
            if fails_at.contains(&call) {
                return Err("no".to_owned());
            }
            there.copy_from_slice(gets);
            Ok(())
        };
        // SAFETY: the two places are in `memory`.
        unsafe { change_with(base, &TWO, patch) }
    }

    #[test]
    fn all_places_are_changed_or_none() {
        let own = [0, 1, 2, 0, 3, 0];
        let mut memory = own;
        assert_eq!((does(&mut memory, &[]), memory), (Ok(()), [0, 7, 8, 0, 9, 0]));
        // (Done already is done.)
        assert_eq!((does(&mut memory, &[1]), memory), (Ok(()), [0, 7, 8, 0, 9, 0]));
        let mut half = [0, 7, 8, 0, 3, 0];
        assert_eq!((does(&mut half, &[]), half), (Ok(()), [0, 7, 8, 0, 9, 0]));
        let mut other = [0, 1, 2, 0, 5, 0];
        assert!(matches!(does(&mut other, &[]), Err(Refused::AsItWas(_))));
        assert_eq!(other, [0, 1, 2, 0, 5, 0]);
        let mut fails = own;
        assert!(matches!(does(&mut fails, &[2]), Err(Refused::AsItWas(_))));
        assert_eq!(fails, own);
        assert!(matches!(does(&mut fails, &[2, 3]), Err(Refused::InPart(_))));
    }

    #[test]
    fn every_place_gets_as_many_bytes_as_it_has() {
        assert!(SITES.iter().all(|s| s.has.len() == s.gets.len() && s.has != s.gets));
    }

    /// The first three are `larp-game`'s too.
    #[test]
    fn the_places_are_those_of_the_engine_s_filters() {
        let build = larp_game::identify(crate::title::BUILD).unwrap();
        let known: Vec<_> = [build.denoiser_filters, build.denoiser_histories].into_iter().flatten().collect();
        for site in &SITES[..3] {
            assert!(known.iter().any(|p| (p.rva, p.expect, p.write) == (site.at, site.has, site.gets)), "{}", site.what);
        }
    }
}
