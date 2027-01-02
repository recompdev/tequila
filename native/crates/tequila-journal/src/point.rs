//! What stands at a point of a mark's picture: "I point at a blurry wall and find it in the file".
//!
//! At a mark on level 4 the journal has the camera (`Eye`) and everything around it with its place (`Near`), so each thing's place in the picture can be
//! worked out. Each is taken for a ball as large as its box: of those the point lies in, the smallest is most likely the one that was meant.
use std::collections::HashMap;
use std::fmt::Write as _;

use crate::file::Journal;

/// The list is made within so long after the mark.
const AFTER: u64 = 3_000_000_000;
const PICTURE: f64 = 0.0;
/// So many are told of.
const TOLD: usize = 12;

struct Eye {
    at: [f64; 3],
    ahead: [f64; 3],
    up: [f64; 3],
    half: [f64; 2],
    /// Pixels of the picture, from top to bottom.
    height: f64,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Eye {
    /// Where a place is in the picture (0 to 1 from the left and from the top), and how far ahead.
    fn sees(&self, place: [f64; 3]) -> Option<([f64; 2], f64)> {
        let way = [0, 1, 2].map(|i| place[i] - self.at[i]);
        let (f, u) = (self.ahead, self.up);
        let right = [f[1] * u[2] - f[2] * u[1], f[2] * u[0] - f[0] * u[2], f[0] * u[1] - f[1] * u[0]];
        let far = dot(way, f);
        (far > 0.05).then(|| ([0.5 + dot(way, right) / far / self.half[0] / 2.0, 0.5 - dot(way, u) / far / self.half[1] / 2.0], far))
    }
}

/// What stands at `x`, `y` (hundredths of the picture from its left and its top) at the mark of that number.
pub fn at(journal: &Journal, mark: u64, [x, y]: [f64; 2]) -> Result<String, String> {
    let marks = journal.rows("Mark", ["mark"]);
    let when = marks.iter().find(|r| r.is[0] == Some(mark as f64)).ok_or_else(|| format!("there is no mark {mark} in this file"))?.time;
    let within = |time: u64| (when..when + AFTER).contains(&time);
    let eyes = journal.rows("Eye", ["x", "y", "z", "ahead_x", "ahead_y", "ahead_z", "up_x", "up_y", "up_z", "half_width", "half_height", "height"]);
    let eye = eyes.iter().find(|r| within(r.time)).ok_or("the camera was not written down at that mark: that needs level 4, and a journal of a build that has it")?;
    let n = eye.is.map(|n| n.unwrap_or(f64::NAN));
    let eye = Eye { at: [n[0], n[1], n[2]], ahead: [n[3], n[4], n[5]], up: [n[6], n[7], n[8]], half: [n[9], n[10]], height: n[11] };
    let off = |there: [f64; 2]| ((there[0] - x / 100.0) * eye.half[0] / eye.half[1]).hypot(there[1] - y / 100.0) * eye.height;
    let mut things: HashMap<u64, ([Option<f64>; 9], f64)> = HashMap::new();
    for r in journal.rows("Near", ["object", "thing", "mesh", "size", "x", "y", "z", "model", "view"]).iter().filter(|r| within(r.time)) {
        let [Some(object), _, Some(_), Some(size), Some(px), Some(py), Some(pz), _, Some(PICTURE)] = r.is else { continue };
        let Some((there, far)) = eye.sees([px, py, pz]) else { continue };
        // (A tiny one is met from a little beside it.)
        if off(there) <= (size / 2.0).max(6.0) {
            things.entry(object.to_bits()).or_insert((r.is, far));
        }
    }
    let mut all: Vec<_> = things.into_values().collect();
    for r in journal.rows("NearTree", ["tree", "detail", "size", "x", "y", "z", "model"]).iter().filter(|r| within(r.time)) {
        let [tree, detail, Some(size), Some(px), Some(py), Some(pz), model] = r.is else { continue };
        let Some((there, far)) = eye.sees([px, py, pz]) else { continue };
        if off(there) <= (size / 2.0).max(6.0) {
            // (Of no type of the engine's: that is how they are told apart below.)
            all.push(([tree, None, detail, Some(size), Some(px), Some(py), Some(pz), model, None], far));
        }
    }
    all.sort_by(|a, b| a.0[3].unwrap_or(0.0).total_cmp(&b.0[3].unwrap_or(0.0)));
    let mut text = format!("At {x:.0} % from the left and {y:.0} % from the top of the picture of mark {mark}, the smallest first ({} in all; grass is not in the file):\n", all.len());
    for (is, far) in all.iter().take(TOLD) {
        let [object, thing, mesh, size, px, py, pz, model, _] = is.map(|n| n.unwrap_or(f64::NAN));
        let name = journal.head.lists.iter().find(|list| list.0 == "thing").and_then(|list| list.1.get(thing as usize)).map_or("a tree or plant", |name| name);
        let _ = writeln!(text, "  {size:5.0} pixels, {far:.0} m ahead: {name}, model {:x}, mesh {}, object {object:.0}, at {px:.0} {py:.0} {pz:.0}", model as u64, mesh + 1.0);
        if thing.is_nan() {
            let times = journal.rows("TreeChange", ["tree"]).iter().filter(|r| r.is[0] == Some(object)).count();
            let _ = writeln!(text, "         {times} times in this file it changes its detail in sight (TreeChange)");
            continue;
        }
        for (kind, what) in [("ObjectChange", "changes its detail or comes and goes"), ("ThingChange", "comes, goes or changes"), ("MirrorChange", "comes into the reflections or leaves them"), ("CarDetail", "changes its detail as a car")] {
            let times = journal.rows(kind, ["object"]).iter().filter(|r| r.is[0] == Some(object)).count();
            if times > 0 {
                let _ = writeln!(text, "         {times} times in this file it {what} ({kind})");
            }
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_has_a_point_in_the_picture() {
        // Looks along y, z is up; sees as far to the side as ahead, and half of that up.
        let eye = Eye { at: [10.0, 0.0, 2.0], ahead: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], half: [1.0, 0.5], height: 1440.0 };
        assert_eq!(eye.sees([10.0, 20.0, 2.0]), Some(([0.5, 0.5], 20.0)));
        assert_eq!(eye.sees([30.0, 20.0, 12.0]), Some(([1.0, 0.0], 20.0)), "right and up is x and z");
        assert_eq!(eye.sees([10.0, -5.0, 2.0]), None);
    }

    #[test]
    fn the_smallest_thing_there_comes_first() {
        use crate::file::tests::raw;
        use crate::kinds::{Eye, Mark, Near};
        const S: u64 = 1_000_000_000;
        let one = |object, view, size, x| Near { object, thing: 5, view, part: 1, mesh: 0, distance: 20.0, size, x, y: 20.0, z: 0.0, model: 0xabc, place: 1 };
        let eye = Eye { x: 0.0, y: 0.0, z: 0.0, ahead_x: 0.0, ahead_y: 1.0, ahead_z: 0.0, up_x: 0.0, up_y: 0.0, up_z: 1.0, half_width: 1.0, half_height: 0.5, height: 1440 };
        let journal = crate::summary::tests::session(
            &[
                raw(100 * S, 1, &Mark { mark: 1, pictured: 1 }),
                raw(100 * S, 1, &eye),
                raw(100 * S, 1, &one(1, 0, 900.0, 1.0)),
                raw(100 * S, 1, &one(2, 0, 100.0, 0.0)),
                raw(100 * S, 1, &one(3, 0, 100.0, 5.0)),
                raw(100 * S, 1, &one(4, 1, 100.0, 0.0)),
            ],
            true,
        );
        let text = at(&journal, 1, [50.0, 50.0]).unwrap();
        let of = |n: u32| text.find(&format!("object {n},"));
        assert!(of(2) < of(1) && of(2).is_some() && of(3).is_none() && of(4).is_none(), "{text}");
        let beside = at(&journal, 1, [62.5, 50.0]).unwrap();
        assert!(beside.contains("object 3,") && !beside.contains("object 2,"), "{beside}");
        assert!(at(&journal, 2, [50.0, 50.0]).is_err());
    }
}
