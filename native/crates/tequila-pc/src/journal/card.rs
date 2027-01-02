//! How hard the card works. While this is asked for, Tequila's lists carry the card's time, as they do while F9 is open.
use std::collections::HashMap;

use tequila_journal::kinds::{CardPace, CardStretch, CardWork, PassTime};
use tequila_journal::{known_part, note, wants};

pub(super) fn asks() -> bool {
    wants::<CardWork>() || wants::<CardPace>()
}

pub(super) fn sample(busy: Option<f32>) {
    note!(CardWork { busy: known_part(busy.map(f64::from)), warm: known_part(crate::panels::overlay::temps::celsius().map(f64::from)) });
    if wants::<CardPace>() {
        let [worked, without, times, longest] = crate::render::work::tap::pace();
        note!(CardPace { worked, without, times, longest });
    }
}

/// The parts of a frame the file has names for, and what each had taken when it was last written.
#[derive(Default)]
pub(super) struct Parts {
    numbers: HashMap<String, u64>,
    /// By number, and whether it was beside the graphics queue.
    written: HashMap<(u64, bool), u64>,
}

impl Parts {
    /// The number of a part, and whether it is a new one. (Two of the clock's can have the same name: a program made anew is still the same part.)
    fn number(&mut self, name: &str) -> (u64, bool) {
        if let Some(&number) = self.numbers.get(name) {
            return (number, false);
        }
        let number = self.numbers.len() as u64 + 1;
        self.numbers.insert(name.to_owned(), number);
        (number, true)
    }
}

/// What each part of the frames has cost the card so far: those that took any time since the last look.
pub(super) fn parts(before: &mut Parts) {
    if !wants::<PassTime>() {
        return;
    }
    let Some(told) = crate::render::clock::running().and_then(|clock| clock.told()) else { return };
    note!(PassFrames { frames: told.frames, without: told.without });
    let mut sums: HashMap<(u64, bool), (u64, u64)> = HashMap::new();
    for part in told.parts {
        let (number, new) = before.number(&part.name);
        if new {
            tequila_journal::fact(&format!("pass {number}"), &part.name);
        }
        let sum = sums.entry((number, part.beside)).or_default();
        (sum.0, sum.1) = (sum.0 + part.time, sum.1 + part.times);
    }
    for ((pass, beside), (time, times)) in sums {
        if before.written.insert((pass, beside), times) != Some(times) {
            note!(PassTime { pass, beside: beside.into(), time, times });
        }
    }
}

/// So many stretches of a burst go into the file with one look: the rest waits for the next, so that nothing else is dropped for want of room.
const AT_ONCE: usize = 40_000;

/// When the card was at each part of the lists of a burst.
pub(super) fn stretches(parts: &mut Parts) {
    if !wants::<CardStretch>() {
        return;
    }
    let Some(clock) = crate::render::clock::running() else { return };
    clock.stretches(AT_ONCE, |s| {
        let (pass, new) = parts.number(s.name);
        if new {
            tequila_journal::fact(&format!("pass {pass}"), s.name);
        }
        note!(CardStretch { list: s.list as u64, queue: s.queue as u64, pass, began: s.began, lasted: s.lasted });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_keeps_its_number() {
        let mut parts = Parts::default();
        assert_eq!(["copies", "cs=1", "copies"].map(|name| parts.number(name)), [(1, true), (2, true), (1, false)]);
    }
}
