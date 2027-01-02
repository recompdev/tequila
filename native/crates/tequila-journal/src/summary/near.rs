//! Everything around the camera at a mark: what is in the picture and in no shadow, and what the reflections do without.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use super::{Summary, TOLD};
use crate::file::Row;

/// Things told of closer together than this are of one mark.
const APART: u64 = 2_000_000_000;
/// Larger than this on the screen, in pixels, one is worth a line.
const LARGE: f64 = 40.0;
/// Nearer than this, in metres, the camera is in its box.
const AT_IT: f64 = 0.5;
/// Of so many of a type not one was asked about for the rays: those come into their scene some other way, or are no part of it.
const NEVER: usize = 3;
/// So many trees without a shadow have a line.
const TREES: usize = 5;
/// As the engine side counts views and what the scene for rays says, by the lists of names in the file's head.
const PICTURE: u64 = 0;
const SUN: u64 = 1;
const IN_THEM: u64 = 0;

/// A thing in the picture.
struct Thing {
    kind: f64,
    /// The finest mesh in the picture, and in the sun's shadow if it is in there. (None: the engine left it out.)
    mesh: Option<u64>,
    in_sun: Option<u64>,
    in_other: bool,
    distance: f64,
    size: f64,
    at: [f64; 3],
    model: Option<f64>,
}

/// The rows of one mark each.
fn groups<const N: usize>(rows: &[Row<N>]) -> Vec<&[Row<N>]> {
    rows.chunk_by(|a, b| b.time.saturating_sub(a.time) < APART).collect()
}

fn finest(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    a.into_iter().chain(b).min()
}

impl Summary<'_> {
    pub(super) fn near(&mut self) {
        let near = self.rows("Near", ["object", "thing", "view", "mesh", "distance", "size", "x", "y", "z", "model"]);
        let rays = self.rows("NearRays", ["object", "how"]);
        let trees = self.rows("NearTree", ["detail", "in_sun", "distance", "size", "x", "y", "z", "model"]);
        if near.is_empty() {
            return;
        }
        self.title("Everything around the camera at a mark");
        says!(self, "(All of it is in the tables: tequila-journal <this file.tqj> csv, Near, NearRays and NearTree. Without grass.)");
        for group in groups(&near) {
            let (from, to) = (group[0].time, group[group.len() - 1].time);
            let mut things: HashMap<u64, Thing> = HashMap::new();
            // (Those of the picture first: the others are only of interest for them.)
            for (picture, r) in [true, false].into_iter().flat_map(|picture| group.iter().map(move |r| (picture, r))) {
                let [Some(object), Some(kind), Some(view), mesh, Some(distance), Some(size), Some(x), Some(y), Some(z), model] = r.is else { continue };
                let (view, mesh) = (view as u64, mesh.map(|mesh| mesh as u64));
                if (view == PICTURE) != picture {
                    continue;
                }
                if picture {
                    let one = things.entry(object.to_bits()).or_insert(Thing { kind, mesh, in_sun: None, in_other: false, distance, size, at: [x, y, z], model });
                    one.mesh = finest(one.mesh, mesh);
                } else if let Some(one) = things.get_mut(&object.to_bits()) {
                    if view == SUN {
                        one.in_sun = finest(one.in_sun, mesh);
                    } else {
                        one.in_other |= mesh.is_some();
                    }
                }
            }
            things.retain(|_, one| one.mesh.is_some());
            // (That it is in them counts most; else what was said first.)
            let mut how: HashMap<u64, u64> = HashMap::new();
            let own = rays.iter().filter(|r| (from.saturating_sub(APART)..to + APART).contains(&r.time));
            for (object, said) in own.filter_map(|r| Some((r.is[0]?.to_bits(), r.is[1]? as u64))) {
                let one = how.entry(object).or_insert(said);
                *one = if said == IN_THEM { said } else { *one };
            }
            let all: HashSet<u64> = group.iter().filter_map(|r| Some(r.is[0]?.to_bits())).collect();
            says!(self, "{}: {} things that the engine chose a mesh for, {} of them in the picture; {} looked at for the scene of the rays, {} are in it.", self.clock(from), all.len(), things.len(), how.len(), how.values().filter(|said| **said == IN_THEM).count());
            self.near_trees(trees.iter().filter(|r| (from..to + APART).contains(&r.time)).collect());
            if things.is_empty() {
                continue;
            }
            let mut kinds: BTreeMap<u64, Vec<(&u64, &Thing)>> = BTreeMap::new();
            things.iter().for_each(|(object, one)| kinds.entry(one.kind as u64).or_default().push((object, one)));
            says!(self, "  In the picture, by the engine's type: how many, in the sun's shadow maps, coarser there than in the picture, in the rays' scene");
            for (kind, own) in &kinds {
                let sun = own.iter().filter(|(_, one)| one.in_sun.is_some()).count();
                let coarser = own.iter().filter(|(_, one)| one.in_sun > one.mesh).count();
                let there = own.iter().filter(|(object, _)| how.get(object) == Some(&IN_THEM)).count();
                says!(self, "    {:6} {sun:6} {coarser:6} {there:6}  {}", own.len(), self.name("thing", *kind as f64));
            }
            // (The camera stands in the box of a larger one: what it is in the picture nobody can say from that.)
            let mut large: Vec<_> = things.iter().filter(|(_, one)| one.size >= LARGE && one.distance >= AT_IT).collect();
            large.sort_by(|a, b| b.1.size.total_cmp(&a.1.size).then(a.0.cmp(b.0)));
            let where_is = |one: &Thing| {
                let model = one.model.map_or_else(|| "?".to_owned(), |model| format!("{:x}", model as u64));
                format!("{:5.0} pixels, {:.0} m away at {:.0} {:.0} {:.0}, model {model}", one.size, one.distance, one.at[0], one.at[1], one.at[2])
            };
            let bare: Vec<_> = large.iter().filter(|(_, one)| one.in_sun.is_none()).collect();
            if !bare.is_empty() {
                says!(self, "  {} of {} large ones are in no map of the sun's shadow (they may stand in the shade, or have none by the makers' will). The largest:", bare.len(), large.len());
                for (_, one) in bare.iter().take(TOLD) {
                    says!(self, "    {}, {}{}", where_is(one), self.name("thing", one.kind), if one.in_other { ", in another map" } else { "" });
                }
            }
            let apart: Vec<u64> = kinds.iter().filter(|(_, own)| own.len() >= NEVER && own.iter().all(|(object, _)| !how.contains_key(object))).map(|(kind, _)| *kind).collect();
            if !how.is_empty() && !apart.is_empty() {
                let names: Vec<_> = apart.iter().map(|kind| self.name("thing", *kind as f64)).collect();
                says!(self, "  Not one was asked about for the scene of the rays: {}. They come into it some other way, or not at all, and are left out below.", names.join(", "));
            }
            let without: Vec<_> = large.iter().filter(|(object, one)| how.get(object) != Some(&IN_THEM) && !apart.contains(&(one.kind as u64))).collect();
            if !how.is_empty() && !without.is_empty() {
                says!(self, "  {} of {} large ones are not in the scene of the rays, so reflections by rays lack them. The largest:", without.len(), large.len());
                for (object, one) in without.iter().take(TOLD) {
                    let why = how.get(object).map_or_else(|| "never asked about".to_owned(), |said| self.name("mirrored", *said as f64));
                    says!(self, "    {}, {}: {why}", where_is(one), self.name("thing", one.kind));
                }
            }
        }
    }
}

impl Summary<'_> {
    /// Trees and plants in the picture of a mark.
    fn near_trees(&mut self, mut own: Vec<&Row<8>>) {
        if own.is_empty() {
            return;
        }
        let bare = own.iter().filter(|r| r.is[1].is_none()).count();
        let coarser = own.iter().filter(|r| r.is[1] > r.is[0]).count();
        says!(self, "  Trees and plants in the picture: {}. In no map of the sun's shadow: {bare}; coarser there than in the picture: {coarser}.", own.len());
        own.retain(|r| r.is[1].is_none() && r.is[3] >= Some(LARGE));
        own.sort_by(|a, b| b.is[3].unwrap_or(0.0).total_cmp(&a.is[3].unwrap_or(0.0)));
        for r in own.iter().take(TREES) {
            let [detail, _, distance, size, x, y, z, model] = r.is.map(|n| n.unwrap_or(f64::NAN));
            says!(self, "    without: {size:5.0} pixels, {distance:.0} m away at {x:.0} {y:.0} {z:.0}, model {model:.0}, {}", self.name("detail", detail));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::session;
    use crate::file::tests::raw;
    use crate::kinds::{Near, NearRays, NearTree};
    use crate::units::UNKNOWN;

    const S: u64 = 1_000_000_000;

    #[test]
    fn what_is_in_no_shadow_and_not_in_the_rays_is_told() {
        let one = |object, view, mesh, size| Near { object, thing: 5, view, part: 10, mesh, distance: 12.0, size, x: 1.0, y: -2.0, z: 3.0, model: 0xabc, place: 1 };
        let tree = |in_sun, size| NearTree { tree: 9, detail: 1, in_sun, distance: 30.0, size, x: 4.0, y: 5.0, z: 6.0, model: 77 };
        let at = |object, how| NearRays { object, sort: 3, how, distance: 12.0, radius: 1.0 };
        let journal = session(
            &[
                raw(100 * S, 1, &one(1, 0, 0, 500.0)),
                raw(100 * S, 1, &one(1, 1, 2, 500.0)),
                raw(100 * S, 1, &one(2, 0, 1, 300.0)),
                raw(100 * S, 1, &one(2, 2, 1, 300.0)),
                raw(100 * S, 1, &one(3, 1, 0, 90.0)),
                raw(100 * S, 1, &one(4, 0, UNKNOWN, 90.0)),
                raw(100 * S, 1, &at(1, 0)),
                raw(100 * S, 1, &tree(2, 90.0)),
                raw(100 * S, 1, &tree(UNKNOWN, 80.0)),
                raw(100 * S, 1, &tree(UNKNOWN, 9.0)),
                raw(100 * S, 1, &at(2, 1)),
            ],
            true,
        );
        let text = super::super::of(&journal);
        for said in [
            "4 things that the engine chose a mesh for, 2 of them in the picture; 2 looked at for the scene of the rays, 1 are in it.",
            "         2      1      1      1  ",
            "Trees and plants in the picture: 3. In no map of the sun's shadow: 2; coarser there than in the picture: 1.",
            "    without:    80 pixels, 30 m away at 4 5 6, model 77",
            "1 of 2 large ones are in no map of the sun's shadow",
            "      300 pixels, 12 m away at 1 -2 3, model abc",
            ", in another map",
            "1 of 2 large ones are not in the scene of the rays",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
    }
}
