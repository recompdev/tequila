//! What the summary says of the cars and people: which came and went in sight, which stay coarse, which the reflections lack; and what the picture had to do
//! without.
use std::collections::HashMap;
use std::fmt::Write as _;

use super::{Part, Row, Summary, TOLD, Witness, grown, middle, spread};

/// The numbers of the lists `became` and `mirrored`.
const APPEARED: f64 = 0.0;
const CAME_BACK: f64 = 1.0;
const VANISHED: f64 = 2.0;
const OTHER_DETAIL: f64 = 3.0;

/// Those rows whose first field is that.
fn of<const N: usize>(rows: &[Row<N>], first: f64) -> Vec<Row<N>> {
    rows.iter().filter(|r| r.is[0] == Some(first)).copied().collect()
}

/// The different first fields, in order.
fn firsts<const N: usize>(rows: &[Row<N>]) -> Vec<f64> {
    firsts_at(rows, 0)
}

/// The different ones of a field, in order.
fn firsts_at<const N: usize>(rows: &[Row<N>], at: usize) -> Vec<f64> {
    let mut all: Vec<_> = rows.iter().filter_map(|r| r.is[at]).collect();
    all.sort_by(f64::total_cmp);
    all.dedup();
    all
}

/// All of a field together.
fn whole<const N: usize>(rows: &[Row<N>], at: usize) -> f64 {
    rows.iter().filter_map(|r| r.is[at]).sum()
}

fn percent(part: f64, all: f64) -> f64 {
    100.0 * part / all.max(1.0)
}

impl Summary<'_> {
    pub(super) fn cars_and_people(&mut self) {
        let since = self.played().first().map_or(0, |r| r.time);
        let mut drawn = self.rows("ThingsDrawn", ["thing", "drawn", "mesh_1", "mesh_2", "mesh_3", "mesh_4", "coarse", "coarse_size", "coarse_distance", "no_room"]);
        drawn.retain(|r| r.time >= since);
        let changes = self.rows("ThingChange", ["thing", "became", "from", "to", "distance", "size", "missed", "there"]);
        if drawn.is_empty() && changes.is_empty() {
            return;
        }
        self.title("Cars and people in the picture");
        for thing in firsts(&drawn) {
            let own = of(&drawn, thing);
            let (n, all) = (own.len() as f64, whole(&own, 1));
            let [one, two, three, four] = [2, 3, 4, 5].map(|at| percent(whole(&own, at), all));
            let name = self.name("thing", thing);
            self.one_of(Part::World, format!("{name} in the picture at a time"), all / n, "count", Witness::Has("ThingsDrawn"));
            if all > 0.0 && whole(&own, 2) != all {
                for (mesh, share) in [one, two, three, four].into_iter().enumerate() {
                    self.state(Part::World, format!("{name} in mesh {}", mesh + 1), share, "%");
                }
            }
            if all == 0.0 {
                says!(self, "{name}: not one was seen in the picture. If there were some, the journal does not recognise them; `ThingAsked` says what it was asked about.");
            } else if whole(&own, 2) == all {
                says!(self, "{name}: {:.1} at a time; always the first mesh, so their detail is chosen somewhere this journal does not see.", all / n);
            } else {
                says!(self, "{name}: {:.1} at a time; {one:.0} % in mesh 1 (the finest), {two:.0} in 2, {three:.0} in 3, {four:.0} in 4.", all / n);
            }
            if let Some(worst) = own.iter().filter(|r| r.is[7].is_some()).max_by(|a, b| a.is[7].unwrap_or(0.0).total_cmp(&b.is[7].unwrap_or(0.0))) {
                let some = own.iter().filter(|r| r.is[6] > Some(0.0)).count() as f64;
                self.state(Part::World, format!("{name} large but coarse, of the looks"), percent(some, n), "%");
                says!(
                    self,
                    "  Large on the screen and yet in mesh 3 or 4: in {:.0} % of the looks; the largest {:.0} pixels, {:.0} m away, at {}.",
                    percent(some, n),
                    worst.is[7].unwrap_or(0.0),
                    worst.is[8].unwrap_or(0.0),
                    self.clock(worst.time)
                );
            }
        }
        if let Some(none) = drawn.last().and_then(|r| r.is[9]).filter(|n| *n > 0.0) {
            says!(self, "{none:.0} times there was no room to follow one.");
        }
        let seen: Vec<_> = changes.iter().filter(|r| r.is[1] != Some(OTHER_DETAIL)).copied().collect();
        if !seen.is_empty() {
            says!(self, "In sight, where the camera had looked all along (how many; the middle distance in m and height on the screen in pixels):");
        }
        // (One that appears is there. If the file says it is not, it is of a build that looked in the wrong place.)
        let appeared: Vec<_> = seen.iter().filter(|r| r.is[1] == Some(APPEARED) && r.is[7].is_some()).collect();
        let sure = appeared.is_empty() || appeared.iter().any(|r| r.is[7] == Some(1.0));
        for thing in firsts(&seen) {
            for became in [APPEARED, CAME_BACK, VANISHED] {
                let own: Vec<_> = of(&seen, thing).into_iter().filter(|r| r.is[1] == Some(became)).collect();
                if own.is_empty() {
                    continue;
                }
                let [away, size] = [4, 5].map(|at| middle(own.iter().filter_map(|r| r.is[at]).collect()));
                let said = format!("{} {}", self.name("thing", thing), self.name("became", became));
                self.events(Part::World, said.clone(), own.len() as f64, Witness::Has("ThingsDrawn"));
                self.state(Part::World, format!("{said}: the middle distance"), away, "m");
                let mut line = format!("  {:6}  {} {}  {away:.0} m, {size:.0} pixels", own.len(), self.name("thing", thing), self.name("became", became));
                if became == VANISHED && !sure {
                    line += "; whether the engine still had them was not recorded rightly";
                } else if became == VANISHED {
                    let [gone, still] = [0.0, 1.0].map(|there| own.iter().filter(|r| r.is[7] == Some(there)).count());
                    line += &format!("; {gone} of them the engine had taken away, {still} it still had (behind something, or not drawn)");
                }
                says!(self, "{line}");
            }
        }
        let meshes: Vec<_> = changes.iter().filter(|r| r.is[1] == Some(OTHER_DETAIL)).collect();
        if !meshes.is_empty() {
            let finer = meshes.iter().filter(|r| r.is[3] < r.is[2]).count();
            says!(self, "{} times one changed its mesh in sight, {finer} times to a finer one.", meshes.len());
        }
        // (That one which the engine has taken away was seen to go, nothing can have hidden. All others may have gone behind something.)
        let mut worst: Vec<_> = seen.iter().filter(|r| r.is[1] != Some(VANISHED) || sure && r.is[7] == Some(0.0)).collect();
        worst.sort_by(|a, b| b.is[5].unwrap_or(0.0).total_cmp(&a.is[5].unwrap_or(0.0)));
        if !worst.is_empty() {
            says!(self, "The largest of these on the screen:");
        }
        for r in worst.iter().take(TOLD) {
            let [Some(thing), Some(became), .., Some(distance), Some(size), Some(missed), _] = r.is else { continue };
            let missed = if missed > 0.0 { format!(", not drawn for {missed:.0} frames") } else { String::new() };
            says!(self, "  {}  {size:4.0} pixels, {distance:.0} m away: {} {}{missed}", self.clock(r.time), self.name("thing", thing), self.name("became", became));
        }
        self.missing.push("cars and people: whether something stood before one that came or went; those with a single mesh; the parts of one apart".into());
        self.mirrors(since);
    }

    /// What of them the ray-traced reflections lack.
    fn mirrors(&mut self, since: u64) {
        let mut all = self.rows("InReflections", ["thing", "drawn", "there", "too_small", "left_before", "never_asked", "largest", "its_distance"]);
        all.retain(|r| r.time >= since);
        let missing = self.rows("NotReflected", ["thing", "why", "distance", "size"]);
        let tests = self.rows("ReflectionTest", ["sort", "asked", "left_before", "too_small"]);
        let mut far = self.rows("ReflectedFrom", ["thing", "from", "drawn", "there", "never_asked"]);
        far.retain(|r| r.time >= since);
        if all.is_empty() {
            return;
        }
        self.title("In the picture, but not in the ray-traced reflections");
        for thing in firsts(&all) {
            let own = of(&all, thing);
            let n = whole(&own, 1);
            let [there, small, before, never] = [2, 3, 4, 5].map(|at| percent(whole(&own, at), n));
            let name = self.name("thing", thing);
            for (said, share) in [("in them", there), ("too small", small), ("left out before", before), ("never asked about", never)] {
                self.state(Part::Reflections, format!("{name}: {said}"), share, "%");
            }
            says!(self, "{}: {there:.0} % are in them, {small:.0} % too small, {before:.0} % left out before their size was asked, {never:.0} % never asked about.", self.name("thing", thing));
            let mut bands: Vec<_> = of(&far, thing).iter().filter_map(|r| r.is[1]).collect();
            bands.sort_by(f64::total_cmp);
            bands.dedup();
            for from in bands {
                let own: Vec<_> = far.iter().filter(|r| r.is[0] == Some(thing) && r.is[1] == Some(from)).copied().collect();
                let n = whole(&own, 2);
                let name = format!("{} from {from:.0} m on", self.name("thing", thing));
                self.state(Part::Reflections, format!("{name}: in them"), percent(whole(&own, 3), n), "%");
                self.state(Part::Reflections, format!("{name}: never asked about"), percent(whole(&own, 4), n), "%");
                says!(self, "  from {from:3.0} m on: {:3.0} % are in them, {:3.0} % never asked about ({n:.0} looks)", percent(whole(&own, 3), n), percent(whole(&own, 4), n));
            }
        }
        let (nothing, asked) = ([2, 3, 4].iter().all(|&at| whole(&all, at) == 0.0), whole(&all, 1) > 0.0);
        if nothing && asked {
            // (Then it is the journal that does not know them again, and nothing can be said.)
            says!(self, "Not one was ever asked about: the journal probably does not recognise them there. Do not believe these numbers.");
        }
        for sort in firsts(&tests) {
            if let Some([_, asked, before, small]) = grown(&of(&tests, sort), since).filter(|g| g[1] > 0.0) {
                says!(self, "  The engine's sort {sort:.0}: {:.0} % left out before, {:.0} % too small, of {asked:.0} it asked about.", percent(before, asked), percent(small, asked));
            }
        }
        if !nothing {
            self.events(Part::Reflections, "large in the picture and missing in them", missing.len() as f64, Witness::Has("InReflections"));
        }
        if !missing.is_empty() && !nothing {
            says!(self, "{} times one that was large in the picture was missing there. The largest:", missing.len());
            let mut worst: Vec<_> = missing.iter().collect();
            worst.sort_by(|a, b| b.is[3].unwrap_or(0.0).total_cmp(&a.is[3].unwrap_or(0.0)));
            for r in worst.iter().take(TOLD) {
                let [Some(thing), Some(why), Some(distance), Some(size)] = r.is else { continue };
                says!(self, "  {}  {size:4.0} pixels, {distance:.0} m away: {}, {}", self.clock(r.time), self.name("thing", thing), self.name("mirrored", why));
            }
        }
        if !nothing {
            self.mirror_changes(since);
        }
    }

    /// When each came into the reflections or left them, while it was in the picture.
    fn mirror_changes(&mut self, since: u64) {
        /// The first name of the file's list: it is in them.
        const IN_THEM: f64 = 0.0;
        let mut all = self.rows("MirrorChange", ["object", "thing", "from", "to", "distance", "size", "seen"]);
        all.retain(|r| r.time >= since && r.is[6] == Some(1.0));
        if all.is_empty() {
            return;
        }
        says!(self, "In sight all the while, and then in them or not in them any more (each is in the timeline, in its frame):");
        for thing in firsts_at(&all, 1) {
            let own: Vec<_> = all.iter().filter(|r| r.is[1] == Some(thing)).collect();
            let name = self.name("thing", thing);
            for (came, said) in [(true, "came into them"), (false, "left them")] {
                let these: Vec<_> = own.iter().filter(|r| (r.is[3] == Some(IN_THEM)) == came).collect();
                if these.is_empty() {
                    continue;
                }
                let of = |at: usize| middle(these.iter().filter_map(|r| r.is[at]).collect());
                // (Why it was not in them before, or is not now.)
                let mut why: HashMap<u64, usize> = HashMap::new();
                these.iter().filter_map(|r| r.is[if came { 2 } else { 3 }]).for_each(|n| *why.entry(n as u64).or_default() += 1);
                let mut why: Vec<_> = why.into_iter().collect();
                why.sort_by_key(|w| (std::cmp::Reverse(w.1), w.0));
                let why: Vec<_> = why.iter().map(|w| format!("{} {}", self.name("mirrored", w.0 as f64), w.1)).collect();
                self.events(Part::Reflections, format!("{name}: {said} in sight"), these.len() as f64, Witness::Has("InReflections"));
                self.state(Part::Reflections, format!("{name}: {said}, the middle distance"), of(4), "m");
                says!(self, "  {:6}  {name} {said}: {:.0} m, {:.0} pixels in the middle; {}: {}", these.len(), of(4), of(5), if came { "before" } else { "since" }, why.join(", "));
            }
            let mut times: HashMap<u64, usize> = HashMap::new();
            own.iter().filter_map(|r| r.is[0]).for_each(|n| *times.entry(n.to_bits()).or_default() += 1);
            let often = times.values().filter(|n| **n >= 4).count();
            if often > 0 {
                says!(self, "  {often} of {} of these went in and out four times or more.", times.len());
            }
        }
        all.sort_by(|a, b| b.is[5].unwrap_or(0.0).total_cmp(&a.is[5].unwrap_or(0.0)));
        says!(self, "The largest of these on the screen:");
        for r in all.iter().take(TOLD) {
            let [_, Some(thing), Some(from), Some(to), Some(distance), Some(size), _] = r.is else { continue };
            says!(self, "  {}  {size:4.0} pixels, {distance:.0} m away: {}, {} -> {}", self.clock(r.time), self.name("thing", thing), self.name("mirrored", from), self.name("mirrored", to));
        }
    }

    /// Lines for the other areas: what there is of the world.
    pub(super) fn streets(&mut self, since: u64) -> Vec<String> {
        let mut lines = Vec::new();
        let there = self.rows("ThingsThere", ["thing", "there", "places"]);
        let mut said = Vec::new();
        for thing in firsts(&there) {
            let own = of(&there, thing);
            if let (Some([_, usual, most]), Some(Row { is: [.., Some(places)], .. })) = (spread(&own, 1, since), own.last())
                && most > 0.0
            {
                said.push(format!("{} {usual:.0} (at most {most:.0} of {places:.0})", self.name("thing", thing)));
                let name = format!("{} the engine has", self.name("thing", thing));
                self.one_of(Part::World, name, usual, "count", Witness::Has("ThingsThere"));
            }
        }
        if !said.is_empty() {
            lines.push(format!("Things the engine has at a time: {}.", said.join(", ")));
        }
        let rows = self.rows("Streets", ["people_wanted", "most_people", "people", "busy_people", "cars", "parked"]);
        if let Some([_, wanted, most]) = spread(&rows, 0, since) {
            self.state(Part::World, "people the game wants", wanted, "count");
            let full = [2, 3, 4, 5].map(|at| spread(&rows, at, since).map_or("?".into(), |[_, usual, _]| format!("{usual:.0}")));
            let [people, busy, cars, parked] = full;
            lines.push(format!("It wanted {wanted:.0} people on average, {most:.0} at the most. How full it says the streets are to be: people {people} %, those with something to do {busy}, cars {cars}, parked ones {parked}."));
        }
        lines
    }

    /// Lines for the other areas: what the picture had to do without.
    pub(super) fn went_without(&mut self, since: u64) -> Vec<String> {
        let mut lines = Vec::new();
        let rows = self.rows("LeftOut", ["no_program", "targets", "state", "arguments", "no_rays", "raw_shadows", "vipt"]);
        if let Some([program, targets, state, arguments, rays, shadows, vipt]) = grown(&rows, since) {
            for (name, n) in [("for want of a program", program), ("for their targets", targets), ("for their state", state), ("for their arguments", arguments)] {
                self.events(Part::Picture, format!("left out {name}"), n, Witness::Has("LeftOut"));
            }
            lines.push(format!(
                "Left out though the engine asked for it: {program:.0} for want of a program, {targets:.0} for their targets, {state:.0} for their state, {arguments:.0} for their arguments. On purpose: {:.0}.",
                rays + shadows + vipt
            ));
        }
        let rows = self.rows("Upscaled", ["pictures", "asked", "back", "short", "long", "bad_numbers", "by_rays"]);
        if let Some([pictures, asked, back, short, long, bad, by_rays]) = grown(&rows, since).filter(|g| g[0] > 0.0) {
            let mut line = format!("The upscaler made {pictures:.0} pictures, {:.0} % with Ray Reconstruction, and began anew {:.0} times", percent(by_rays, pictures), asked + back + short + long + bad);
            self.state(Part::Picture, "pictures with Ray Reconstruction", percent(by_rays, pictures), "%");
            self.events(Part::Picture, "the upscaler began anew", asked + back + short + long + bad, Witness::Has("Upscaled"));
            let lost: Vec<_> = self.rows("HistoryLost", ["why", "frames"]).into_iter().filter(|r| r.time >= since).collect();
            let told: Vec<_> = firsts(&lost).iter().map(|&why| format!("{} ({})", self.name("lost", why), of(&lost, why).len())).collect();
            line += &if told.is_empty() { ".".to_owned() } else { format!(": {}.", told.join(", ")) };
            // (In a menu or behind one nobody sees it.)
            let still: Vec<_> = self.j.rows("Moment", ["in_a_menu", "loading"]).iter().filter(|r| r.is.iter().any(|n| *n > Some(0.0))).map(|r| r.time).collect();
            const NEAR: u64 = 3_000_000_000;
            let in_play: Vec<_> = lost.iter().filter(|r| !still.iter().any(|t| t.abs_diff(r.time) < NEAR)).map(|r| self.clock(r.time)).collect();
            if !in_play.is_empty() {
                line += &format!(" In play {} times, first at {}.", in_play.len(), in_play.iter().take(5).cloned().collect::<Vec<_>>().join(", "));
            }
            lines.push(line);
        }
        let rows = self.rows("WithoutRays", ["reason", "times"]);
        for reason in firsts(&rows) {
            let own = of(&rows, reason);
            // (A reason's first record is behind its first time.)
            let before = own.iter().rev().find(|r| r.time < since).and_then(|r| r.is[1]).unwrap_or(0.0);
            let times = own.last().and_then(|r| r.is[1]).unwrap_or(0.0) - before;
            if times > 0.0 {
                let why = self.j.fact(&format!("Ray Reconstruction without, reason {reason:.0}")).unwrap_or("?").to_owned();
                lines.push(format!("Ray Reconstruction left out, or without a part, {times:.0} times: {why}."));
            }
        }
        let rows = self.rows("Generated", ["asked", "made", "stands", "own", "generated", "nothing", "cut", "failed"]);
        if rows.iter().any(|r| r.is[0] > Some(0.0))
            && let Some([_, _, _, own, generated, nothing, cut, failed]) = grown(&rows, since)
        {
            self.state(Part::Picture, "generated pictures to one of the engine's", generated / own.max(1.0), "count");
            self.events(Part::Picture, "frames that got no generated one", nothing + cut + failed, Witness::Has("Generated"));
            let mut stands: Vec<(f64, usize)> = Vec::new();
            for how in rows.iter().filter(|r| r.time >= since).filter_map(|r| r.is[2]) {
                match stands.iter_mut().find(|s| s.0 == how) {
                    Some(s) => s.1 += 1,
                    None => stands.push((how, 1)),
                }
            }
            stands.sort_by_key(|s| std::cmp::Reverse(s.1));
            let all = stands.iter().map(|s| s.1).sum::<usize>() as f64;
            let how: Vec<_> = stands.iter().map(|s| format!("{} ({:.0} % of the time)", self.name("generates", s.0), percent(s.1 as f64, all))).collect();
            lines.push(format!(
                "Shown: {own:.0} of the engine's own pictures and {generated:.0} generated: {}. Frames that got none: {nothing:.0} with nothing to make them from, {cut:.0} just after a cut, {failed:.0} that went wrong.",
                how.join(", ")
            ));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::super::of;
    use super::super::tests::session;
    use crate::UNKNOWN;
    use crate::file::tests::raw;
    use crate::kinds::{Generated, HistoryLost, InReflections, LeftOut, MirrorChange, NotReflected, ReflectedFrom, ReflectionTest, Streets, ThingChange, ThingsDrawn, ThingsThere, Upscaled, WithoutRays};

    const S: u64 = 1_000_000_000;

    fn drawn(thing: u64, coarse: u64) -> ThingsDrawn {
        let (coarse_size, coarse_distance) = if coarse > 0 { (140.0, 33.0) } else { (f64::NAN, f64::NAN) };
        ThingsDrawn { thing, drawn: 10, mesh_1: 5, mesh_2: 3, mesh_3: 2, mesh_4: 0, coarse, coarse_size, coarse_distance, no_room: 0 }
    }

    fn change(became: u64, from: u64, to: u64, size: f64, there: u64) -> ThingChange {
        ThingChange { object: 1, thing: 2, became, from, to, distance: 40.0, size, missed: if became == 0 { 0 } else { 6 }, there, speed: 9.0, model: 3 }
    }

    #[test]
    fn cars_and_people_in_sight() {
        assert!(!of(&session(&[], true)).contains("Cars and people"), "nobody asked for them");
        let more = [
            raw(20 * S, 1, &drawn(2, 0)),
            raw(20 * S, 1, &drawn(3, 0)),
            raw(21 * S, 1, &drawn(2, 1)),
            raw(30 * S, 1, &change(0, UNKNOWN, 2, 200.0, 1)),
            raw(31 * S, 1, &change(2, 1, UNKNOWN, 90.0, 0)),
            raw(32 * S, 1, &change(2, 1, UNKNOWN, 300.0, 1)),
            raw(33 * S, 1, &change(3, 2, 1, 50.0, 1)),
        ];
        let text = of(&session(&more, true));
        for said in [
            "thing 2: 10.0 at a time; 50 % in mesh 1 (the finest), 30 in 2, 20 in 3, 0 in 4.",
            "in 50 % of the looks; the largest 140 pixels, 33 m away, at 14:07:01.",
            "       1  thing 2 became 0  40 m, 200 pixels",
            "       2  thing 2 became 2  40 m, 300 pixels; 1 of them the engine had taken away, 1 it still had",
            "1 times one changed its mesh in sight, 1 times to a finer one.",
            "14:07:11    90 pixels, 40 m away: thing 2 became 2, not drawn for 6 frames",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        // (One that may have gone behind something is not among the worst.)
        assert!(!text.contains("14:07:12") && !text.contains("NaN") && !text.contains("reflections\n---"), "{text}");
    }

    #[test]
    fn when_they_came_into_the_reflections() {
        let one = |from, to, distance, seen| MirrorChange { object: 1, thing: 2, from, to, distance, size: 60.0, seen, speed: 9.0, model: 3 };
        let more = [
            raw(20 * S, 1, &InReflections { thing: 2, drawn: 10, there: 6, too_small: 4, left_before: 0, never_asked: 0, largest: 90.0, its_distance: 20.0 }),
            raw(20 * S, 1, &drawn(2, 0)),
            raw(21 * S, 1, &one(1, 0, 50.0, 1)),
            raw(22 * S, 1, &one(0, 3, 70.0, 1)),
            raw(23 * S, 1, &one(1, 0, 52.0, 1)),
            raw(24 * S, 1, &one(0, 1, 60.0, 1)),
            // (The camera had just turned to it.)
            raw(25 * S, 1, &one(1, 0, 500.0, 0)),
        ];
        let text = of(&session(&more, true));
        for said in ["       2  thing 2 came into them: ", " 60 pixels in the middle; before: mirrored 1 2", "       2  thing 2 left them: ", "since: mirrored 1 1, mirrored 3 1", "1 of 1 of these went in and out four times", "14:07:01    60 pixels, 50 m away: thing 2, mirrored 1 -> mirrored 0"] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("500 m away"), "{text}");
    }

    #[test]
    fn what_the_reflections_lack() {
        let there = |there, never_asked| InReflections { thing: 2, drawn: 10, there, too_small: 0, left_before: 0, never_asked, largest: 90.0, its_distance: 20.0 };
        let from = |from, there, never_asked| ReflectedFrom {
            thing: 2, from, drawn: 10, there, too_small: 0, left_before: 0, never_asked, all_there: 1, any_there: 3, all_never: 0, any_never: 2,
        };
        let more = [
            raw(20 * S, 1, &drawn(2, 0)),
            raw(20 * S, 1, &InReflections { thing: 2, drawn: 10, there: 6, too_small: 3, left_before: 1, never_asked: 0, largest: 90.0, its_distance: 20.0 }),
            raw(20 * S, 1, &ReflectionTest { sort: 4, asked: 0, left_before: 0, too_small: 0 }),
            raw(40 * S, 1, &ReflectionTest { sort: 4, asked: 200, left_before: 20, too_small: 100 }),
            raw(20 * S, 1, &from(0.0, 8, 0)),
            raw(20 * S, 1, &from(32.0, 0, 5)),
            raw(21 * S, 1, &from(32.0, 1, 4)),
            raw(41 * S, 1, &NotReflected { object: 1, thing: 2, why: 1, distance: 20.0, size: 90.0, model: 3 }),
        ];
        let text = of(&session(&more, true));
        for said in [
            "thing 2: 60 % are in them, 30 % too small, 10 % left out before their size was asked, 0 % never asked about.",
            "  from   0 m on:  80 % are in them,   0 % never asked about (10 looks)",
            "  from  32 m on:   5 % are in them,  45 % never asked about (20 looks)",
            "The engine's sort 4: 10 % left out before, 50 % too small, of 200 it asked about.",
            "14:07:21    90 pixels, 20 m away: thing 2, mirrored 1",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("Do not believe"), "{text}");
        let text = of(&session(&[raw(20 * S, 1, &drawn(2, 0)), raw(20 * S, 1, &there(0, 10))], true));
        assert!(text.contains("Do not believe these numbers."), "{text}");
    }

    #[test]
    fn what_there_was_and_what_was_left_out() {
        let mut more = Vec::new();
        for s in [5, 20, 180u64] {
            more.push(raw(s * S, s, &ThingsThere { thing: 2, there: s, places: 300 }));
            more.push(raw(s * S, s, &ThingsThere { thing: 7, there: 0, places: 10 }));
            more.push(raw(s * S, s, &Streets { people_wanted: 100, most_people: 100.0, people: 80.0, busy_people: 70.0, cars: 60.0, parked: f64::NAN }));
            more.push(raw(s * S, s, &LeftOut { no_program: s, targets: 0, state: 0, arguments: 0, no_rays: s, raw_shadows: 0, vipt: 0 }));
            more.push(raw(s * S, s, &Upscaled { pictures: s * 10, asked: 0, back: 0, short: u64::from(s > 100), long: 0, bad_numbers: 0, by_rays: s * 5 }));
            more.push(raw(s * S, s, &WithoutRays { reason: 0, times: s }));
            more.push(raw(s * S, s, &Generated { asked: 1, made: 1, stands: 1, own: s * 10, generated: s * 10, nothing: 0, cut: u64::from(s > 100), failed: 0 }));
        }
        more.push(raw(100 * S, 100, &HistoryLost { why: 2, frames: 3 }));
        let text = of(&session(&more, true));
        for said in [
            "Things the engine has at a time: thing 2 100 (at most 180 of 300).",
            "It wanted 100 people on average, 100 at the most. How full it says the streets are to be: people 80 %, those with something to do 70, cars 60, parked ones ?.",
            "for want of a program, 0 for their targets",
            "50 % with Ray Reconstruction, and began anew 1 times: lost 2 (1). In play 1 times, first at 14:08:20.",
            "Ray Reconstruction left out, or without a part, 175 times: ?.",
            "generates 1 (100 % of the time). Frames that got none: 0 with nothing to make them from, 1 just after a cut, 0 that went wrong.",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("NaN") && !text.contains("Everything else"), "{text}");
    }
}
