//! Where the pads that are not Sony's come from: SDL if its library is there ([`sdl`]), else Windows' Xbox pads ([`xinput`]) and, in the places
//! these leave empty, those read by ourselves ([`generic`], [`stadia`]).
//!
//! `LARP_GENERIC_PADS=0`: no other controllers; `LARP_HID_PADS=0`: no Stadia controller; `LARP_PAD_BUTTONS`: the numbers of a pad's buttons. A
//! menu changes the first two while the game runs, and sets the player's own map of the buttons.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use crate::feedback::Motors;
use crate::pad::{PADS, PadState};
use crate::{generic, impulse, sdl, stadia, xinput};

fn asked(name: &str) -> AtomicBool {
    AtomicBool::new(std::env::var(name).map_or(true, |value| value.trim() != "0"))
}

static GENERIC: LazyLock<AtomicBool> = LazyLock::new(|| asked("LARP_GENERIC_PADS"));
static STADIA: LazyLock<AtomicBool> = LazyLock::new(|| asked("LARP_HID_PADS"));
/// Counts the changes of the two: who left a pad out looks at it again.
static CHANGES: AtomicU64 = AtomicU64::new(0);
/// SDL is not there: we look for the other pads ourselves.
static OURSELVES: AtomicBool = AtomicBool::new(false);

/// Whether controllers of other makers are read.
pub fn generic() -> bool {
    GENERIC.load(Relaxed)
}

/// Whether a Stadia controller is read.
pub fn stadia() -> bool {
    STADIA.load(Relaxed)
}

pub fn set_generic(on: bool) {
    if GENERIC.swap(on, Relaxed) != on {
        CHANGES.fetch_add(1, Relaxed);
    }
}

pub fn set_stadia(on: bool) {
    if STADIA.swap(on, Relaxed) != on {
        CHANGES.fetch_add(1, Relaxed);
    }
}

pub(crate) fn generation() -> u64 {
    CHANGES.load(Relaxed)
}

/// The player's own map of a pad's buttons as it is written in `controls.ini` (`pad_buttons`): their numbers for A, B, X, Y, LB, RB, LT, RT, View,
/// Menu, LS, RS, then up, down, left, right, then the paddles R1, L1, R2, L2; 0 for none. `None`: the layout of the pad's maker.
pub fn button_map() -> Option<String> {
    generic::mapped_text()
}

/// Counts from the pads' next reading. Whoever sets it writes it down.
pub fn set_button_map(map: Option<&str>) {
    generic::set_mapped(map);
}

/// Such a map of the numbers a player pressed one after the other.
pub fn button_map_of(numbers: &[u16; 20]) -> String {
    generic::text_of(numbers)
}

/// The numbers of the buttons that are down on the pads such a map is for; `None` without such a pad (SDL needs no map).
pub fn numbers_down() -> Option<Vec<u16>> {
    (generic::count() > 0).then(generic::held)
}

/// Whether one of them has its d-pad as a hat switch, which needs no numbers.
pub fn has_hat() -> bool {
    generic::any_hat()
}

/// Begins to look for pads; `map` is the player's own of their buttons. SDL takes its time to start; until then there are the Xbox pads.
pub(crate) fn start(map: Option<&str>) {
    xinput::start();
    generic::set_mapped(map);
    let looking = std::thread::Builder::new().name("input: SDL".into()).spawn(|| {
        let why = sdl::run();
        tracing::info!("pads: read by Windows and ourselves: {why}");
        OURSELVES.store(true, Relaxed);
    });
    if let Err(why) = looking {
        tracing::warn!(%why, "pads: only Xbox and PlayStation pads");
    }
}

/// Whether there is a pad that is not Sony's (or one of Sony's that SDL reads).
pub(crate) fn connected() -> bool {
    xinput::connected() || sdl::active() && sdl::pads().iter().any(Option::is_some) || OURSELVES.load(Relaxed) && !others().is_empty()
}

/// Whether the only pad is in the first place.
pub(crate) fn only_the_first() -> bool {
    let there = if sdl::active() { sdl::pads().map(|pad| pad.is_some()) } else { xinput::there() };
    there == [true, false, false, false]
}

fn others() -> Vec<PadState> {
    let mut pads = if generic() { generic::pads() } else { Vec::new() };
    pads.extend(stadia::latest());
    pads
}

/// Each into the next place that is empty; more than there are places are left out.
fn fill(places: &mut [Option<PadState>; PADS], others: Vec<PadState>) {
    for (place, pad) in places.iter_mut().filter(|place| place.is_none()).zip(others) {
        *place = Some(pad);
    }
}

/// Whether the player wants the keyboard and the mouse only (`LARP_NO_PADS=1`, the menu's Controls): no pad has a say then.
pub(crate) fn left_out() -> bool {
    static OUT: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("LARP_NO_PADS").is_ok_and(|on| on.trim() == "1"));
    *OUT
}

/// What the pads read now, by their places; `xbox` is what the Xbox pads read before. For the game's thread: nothing here waits for a pad.
pub(crate) fn read(xbox: &mut [Option<PadState>; PADS]) -> [Option<PadState>; PADS] {
    if sdl::active() {
        return sdl::pads();
    }
    xinput::read(xbox);
    let mut places = *xbox;
    if OURSELVES.load(Relaxed) {
        fill(&mut places, others());
    }
    places
}

/// Clears any held SDL3/XInput rumble on `place`, bypassing `impulse::grip` so
/// SDL3's resend loop stops fighting `Windows.Gaming.Input` after takeover.
pub(crate) fn clear_host_rumble(place: usize) {
    if sdl::active() {
        sdl::rumble(place, Motors::NONE);
    } else {
        xinput::rumble(place, Motors::NONE);
    }
}

/// Turns the motors of the pad in a place. This can take a while.
pub(crate) fn rumble(place: usize, motors: Motors) {
    if impulse::grip(place, motors) {
        // (It turns all four motors of this pad.)
        return;
    }
    if sdl::active() {
        sdl::rumble(place, motors);
    } else {
        // (The others have none that we know how to turn, and are not in Windows' places.)
        xinput::rumble(place, motors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{A, B, X, Y};

    #[test]
    fn other_pads_go_where_no_xbox_pad_is() {
        let pad = |buttons| PadState { buttons, ..PadState::REST };
        let mut places = [None, Some(pad(A)), None, None];
        fill(&mut places, vec![pad(B), pad(X)]);
        assert_eq!(places, [Some(pad(B)), Some(pad(A)), Some(pad(X)), None]);
        fill(&mut places, vec![pad(Y), pad(Y)]);
        assert_eq!(places[3], Some(pad(Y)));
    }

    #[test]
    fn a_change_is_counted_once() {
        let before = generation();
        let was = generic();
        set_generic(!was);
        set_generic(!was);
        assert_eq!((generic(), generation()), (!was, before + 1));
        set_generic(was);
    }
}
