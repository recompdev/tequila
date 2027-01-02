//! Faults of the title that end the game, draw something wrong or spoil a save, each put right at the place where it
//! is made and each with a switch of its own:
//!
//! | switch (`=0` turns it off)     | what                                                                  |
//! |--------------------------------|-----------------------------------------------------------------------|
//! | `LARP_FIX_TALL_DISPATCH`       | compute passes of the faces' network with more rows than D3D12 allows |
//! | `LARP_FIX_LAMP_MAPS`           | two lamps of a frame in one shadow map                                |
//! | `LARP_FIX_LIGHT_CACHE`         | an indirect light cache made for the setting before                   |
//! | `LARP_FIX_VIEW_CORNERS`        | the far corners of the view, metres aside                             |
//! | `LARP_FIX_HALF_PLACED`         | a placed thing that others see before it is made                      |
//! | `LARP_FIX_SAVE_BEFORE_SUSPEND` | a save cut off because the player leaves the game                     |
//!
//! Every byte of the title that one of them relies on is compared first. One that does not fit this build is left
//! out, whole, and said in the log; the others do not need it.
//!
//! Of the same family and elsewhere: `first_speed` (a new thing that seems to have come from the middle of the world), `node_lock`, `vehcontacts`, `wheelguard`, `junctionguard`, `vehicleguard`,
//! `crashguard`, `entity_components`, `interior_bounds`, `object_room`, `long_session_pools`, `buffer_deadline`, and
//! which output the sound plays on in `tequila-sound`.
//!
//! What is wrong in the title, where, and how each is put right come from EngineHook (GPL-3.0-or-later): its tall
//! dispatches, title fixes and title saves. Checked against the title's code and written for Tequila Native.

mod edits;
mod half_placed;
mod lamp_maps;
mod light_cache;
#[cfg(test)]
mod retail_tests;
mod save_first;
mod tall_dispatch;
mod view_corners;

use super::title_code::{Site, guard};

/// Puts one fix into the program at an address.
type Place = unsafe fn(usize) -> Result<(), String>;

struct Fix {
    switch: &'static str,
    what: &'static str,
    /// What the game does without it.
    without: &'static str,
    place: Place,
    /// Everything it compares.
    #[cfg_attr(not(test), expect(dead_code, reason = "for the tests"))]
    sites: fn() -> Vec<&'static Site>,
}

const FIXES: [Fix; 6] = [
    Fix {
        switch: "LARP_FIX_TALL_DISPATCH",
        what: "tall compute passes in parts",
        without: "a pass over more than 65,535 rows asks for what D3D12 does not allow",
        place: tall_dispatch::place,
        sites: tall_dispatch::sites,
    },
    Fix {
        switch: "LARP_FIX_LAMP_MAPS",
        what: "a shadow map for each lamp",
        without: "a ninth small lamp shares the map of a larger one",
        place: lamp_maps::place,
        sites: lamp_maps::sites,
    },
    Fix {
        switch: "LARP_FIX_LIGHT_CACHE",
        what: "the light cache as large as its setting",
        without: "after a change of the setting far indirect light is missing until the next reset",
        place: light_cache::place,
        sites: light_cache::sites,
    },
    Fix {
        switch: "LARP_FIX_VIEW_CORNERS",
        what: "the corners of the view in double precision",
        without: "things at the edge of the picture may be left out for a frame",
        place: view_corners::place,
        sites: view_corners::sites,
    },
    Fix {
        switch: "LARP_FIX_HALF_PLACED",
        what: "placed things known once they are made",
        without: "clearing the world while a thing is placed may end the game",
        place: half_placed::place,
        sites: half_placed::sites,
    },
    Fix {
        switch: "LARP_FIX_SAVE_BEFORE_SUSPEND",
        what: "a save in the making goes before the end",
        without: "leaving the game may cut off a save",
        place: save_first::place,
        sites: save_first::sites,
    },
];

/// Puts all of them in that are not switched off.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    for fix in &FIXES {
        // SAFETY: by contract; each compares its places before it writes.
        guard(fix.switch, fix.what, fix.without, || unsafe { (fix.place)(base) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    #[test]
    fn every_fix_has_its_own_switch() {
        for (i, fix) in FIXES.iter().enumerate() {
            assert!(fix.switch.starts_with("LARP_FIX_"), "{}", fix.switch);
            assert!(FIXES[..i].iter().all(|other| other.switch != fix.switch), "{}", fix.switch);
        }
    }

    #[test]
    fn a_switch_at_nought_leaves_the_program_alone() {
        for fix in &FIXES {
            let sites = (fix.sites)();
            let image = Image::new(&sites);
            let changed = || sites.iter().any(|s| image.read(s.at, s.bytes.len()) != s.bytes);
            let put = || {
                // SAFETY: the test's own image, of which nothing runs.
                guard(fix.switch, fix.what, fix.without, || unsafe { (fix.place)(image.base) })
            };
            // SAFETY: on Windows variables may change while others are read, and only this test has these.
            unsafe { std::env::set_var(fix.switch, "0") };
            put();
            assert!(!changed(), "{} is off", fix.switch);
            // SAFETY: as above.
            unsafe { std::env::remove_var(fix.switch) };
            put();
            assert!(changed(), "{} is on", fix.switch);
        }
    }

    #[test]
    fn another_builds_code_is_left_alone_by_every_fix() {
        for fix in &FIXES {
            let sites = (fix.sites)();
            Image::new(&sites).refuses_other_code(&sites, fix.place);
        }
    }

    /// No two look at the same bytes, so the order they go in does not matter.
    #[test]
    fn the_places_of_the_fixes_are_apart() {
        let place = |fix: &Fix, s: &Site| (s.at, s.at + s.bytes.len(), fix.switch);
        let mut all: Vec<_> =
            FIXES.iter().flat_map(|fix| (fix.sites)().into_iter().map(move |s| place(fix, s))).collect();
        all.sort_unstable();
        for pair in all.windows(2) {
            assert!(pair[0].1 <= pair[1].0, "{pair:x?}");
        }
    }
}
