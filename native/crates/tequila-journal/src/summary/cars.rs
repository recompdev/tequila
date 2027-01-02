//! What the summary says of cars that change their detail: how often one did in sight, and how long one was coarser than it was to be.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::{Part, Summary, TOLD, Witness, middle};

impl Summary<'_> {
    pub(super) fn cars(&mut self) {
        let rows = self.rows("CarDetail", ["object", "from", "to", "wanted", "distance", "size", "seen"]);
        if rows.is_empty() {
            return;
        }
        self.title("Cars that changed their detail");
        // (None is known: nothing of its model was loaded.)
        let looks: Vec<_> = rows.iter().filter(|r| r.is[1] != r.is[2]).collect();
        let finer = looks.iter().filter(|r| r.is[2].unwrap_or(f64::MAX) < r.is[1].unwrap_or(f64::MAX)).count();
        says!(
            self,
            "{} times what is loaded of one's model changed while it was in the picture, {finer} times to a finer detail; at {:.0} m and {:.0} pixels in the middle.",
            looks.len(),
            middle(looks.iter().filter_map(|r| r.is[4]).collect()),
            middle(looks.iter().filter_map(|r| r.is[5]).collect())
        );
        self.events(Part::World, "cars whose detail changed in the picture", looks.len() as f64, Witness::Has("CarDetail"));
        // How long one was coarser than its distance asks for: from the record that says so to the next one of it that does not.
        let mut since: BTreeMap<u64, u64> = BTreeMap::new();
        let mut waits = Vec::new();
        for r in &rows {
            let ([Some(object), _, to, Some(wanted), _, Some(size), _], time) = (r.is, r.time) else { continue };
            if to.is_none_or(|to| to > wanted) {
                since.entry(object as u64).or_insert(time);
            } else if let Some(from) = since.remove(&(object as u64)) {
                waits.push(((time - from) as f64 / 1e9, size, time));
            }
        }
        if !waits.is_empty() {
            let longest = waits.iter().map(|w| w.0).fold(0.0, f64::max);
            let usual = middle(waits.iter().map(|w| w.0).collect());
            says!(self, "{} times one was coarser than its distance asks for until that had come: {usual:.1} s in the middle, {longest:.1} s at the most.", waits.len());
            self.state(Part::World, "a car coarser than it is to be, in the middle", usual, "s");
        }
        if !since.is_empty() {
            says!(self, "{} were still coarser when last told of.", since.len());
        }
        let mut worst = looks;
        worst.sort_by(|a, b| b.is[5].unwrap_or(0.0).total_cmp(&a.is[5].unwrap_or(0.0)));
        if !worst.is_empty() {
            says!(self, "The largest of these on the screen (0 is the finest):");
        }
        let detail = |n: Option<f64>| n.map_or("nothing".to_owned(), |n| format!("{n:.0}"));
        for r in worst.iter().take(TOLD) {
            let away = r.is[4].unwrap_or(f64::NAN);
            says!(self, "  {}  {:4.0} pixels, {away:.0} m away: from {} to {}, to be {}", self.clock(r.time), r.is[5].unwrap_or(0.0), detail(r.is[1]), detail(r.is[2]), detail(r.is[3]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::session;
    use crate::UNKNOWN;
    use crate::file::tests::raw;
    use crate::kinds::CarDetail;

    const S: u64 = 1_000_000_000;

    #[test]
    fn a_car_waits_for_its_detail() {
        let car = |object, from, to, was_wanted, wanted, size| CarDetail { object, from, to, was_wanted, wanted, distance: 30.0, size, seen: 1, speed: 9.0, model: 3 };
        let more = [
            raw(20 * S, 1, &car(7, 2, 2, 2, 1, 90.0)),
            raw(24 * S, 2, &car(7, 2, 1, 1, 1, 200.0)),
            raw(25 * S, 3, &car(8, 1, UNKNOWN, 1, 1, 60.0)),
        ];
        let text = super::super::of(&session(&more, true));
        for said in [
            "2 times what is loaded of one's model changed while it was in the picture, 1 times to a finer detail; at 30 m",
            "1 times one was coarser than its distance asks for until that had come: 4.0 s in the middle, 4.0 s at the most.",
            "1 were still coarser when last told of.",
            " 200 pixels, 30 m away: from 2 to 1, to be 1",
            "  60 pixels, 30 m away: from 1 to nothing, to be 1",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
    }
}
