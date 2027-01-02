//! Which values of the signature an export or an attribute holds, and where.
//! The record of a program names only the first of each; the others follow from
//! the order in which the console compiler hands the places out. It goes through
//! the signature in its order. Where it packs, a half between the vertices takes
//! a channel for every two components, behind what is there already, in the first
//! place that has room and interpolates the same way. Everything else keeps its
//! row and columns; next to packed halves each type of a row has its own place.

use super::super::Refused;
use super::record::{Attribute, Exported};
use crate::clean::{Interpolation, Parameter, Scalar, Semantic};

const CHANNELS: u8 = 4;

/// A value of the signature in one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    pub number: u8,
    /// Its first channel.
    pub from: u8,
    /// Two halves to a channel.
    pub packed: bool,
}

impl Held {
    /// The channel of a component, and whether it is in the high half.
    pub fn at(self, part: u8) -> (u8, bool) {
        if self.packed { (self.from + part / 2, part % 2 == 1) } else { (self.from + part, false) }
    }
}

/// The values of each place, as the record numbers them.
pub type Places = Vec<Vec<Held>>;

fn handed_out(all: &[Parameter], packs: bool) -> Places {
    let mut places: Places = vec![];
    // The channels taken where halves are packed; `None` for the other places.
    let mut taken: Vec<Option<u8>> = vec![];
    let mine = |p: &Parameter| p.place.filter(|_| p.semantic != Semantic::Position);
    let packed = |p: &Parameter| packs && p.ty.scalar == Scalar::F16 && p.interpolation != Interpolation::Flat;
    let any = all.iter().any(|p| packed(p) && mine(p).is_some());
    for (number, p) in (0..).zip(all) {
        let (Some(at), packed) = (mine(p), packed(p)) else { continue };
        let need = p.ty.width.div_ceil(2);
        let first = |k: usize| &all[usize::from(places[k][0].number)];
        let fits = |&k: &usize| match (packed, taken[k]) {
            (true, Some(n)) => n + need <= CHANNELS && first(k).interpolation == p.interpolation,
            (false, None) => first(k).place.is_some_and(|x| x.row == at.row) && (!any || first(k).ty.scalar == p.ty.scalar),
            _ => false,
        };
        let k = (0..places.len()).find(fits).unwrap_or_else(|| {
            places.push(vec![]);
            taken.push(packed.then_some(0));
            places.len() - 1
        });
        // The first stands at its column all the same, and those behind it are
        // counted from the start: what they reach of it is theirs.
        let next = taken[k].as_mut().map(|n| std::mem::replace(n, *n + need));
        let from = next.filter(|_| !places[k].is_empty()).unwrap_or(at.column);
        places[k].push(Held { number, from, packed });
    }
    places
}

/// The places where nothing is packed: what a compiler does that nobody told.
pub fn unpacked(all: &[Parameter]) -> Places {
    handed_out(all, false)
}

/// The places of the values a program gives: the way of handing them out that
/// the record agrees with. Where both do, halves are packed: no program of the
/// title was seen that only the other way fits.
pub fn given(all: &[Parameter], listed: &[Exported]) -> Result<Places, Refused> {
    let agree = |places: &Places| {
        let same = |(k, places): (u8, &Vec<Held>)| {
            let first = &all[usize::from(places[0].number)];
            let row = first.place.map(|at| at.row);
            // It is said of the first value alone.
            let packed = places[0].packed && first.ty.width > 1;
            let mut own = listed.iter().filter(|e| e.param == k);
            own.next().is_some_and(|e| Some(e.row) == row && e.packed == packed) && own.next().is_none()
        };
        places.len() == listed.len() && (0..).zip(places).all(same)
    };
    let places = [true, false].map(|packs| handed_out(all, packs)).into_iter().find(agree);
    places.ok_or(Refused::not_yet(0, "exports in another order than the signature"))
}

/// The places of the values a pixel reads, which has none for those that hold
/// nothing it reads.
pub fn read(all: &[Parameter], listed: &[Attribute]) -> Result<Places, Refused> {
    let find = |packs: bool| -> Option<Places> {
        let places = handed_out(all, packs);
        let own = |a: &Attribute| -> Vec<&Vec<Held>> { places.iter().filter(|held| says(all, held, a)).collect() };
        let of = |(k, a): (usize, &Attribute)| {
            // Several that look alike stand in their order, if all are there.
            let (own, like) = (own(a), |b: &&Attribute| own(b) == own(a));
            let before = listed[..k].iter().filter(like).count();
            (listed.iter().filter(like).count() == own.len()).then(|| own[before].clone())
        };
        listed.iter().enumerate().map(of).collect()
    };
    let places = [true, false].into_iter().find_map(find);
    places.ok_or(Refused::not_yet(0, "attributes in another order than the signature"))
}

/// Whether the record says `a` of a place that holds these.
fn says(all: &[Parameter], held: &[Held], a: &Attribute) -> bool {
    let of = |h: &Held| &all[usize::from(h.number)];
    let row = |h: &Held| of(h).place.map(|at| at.row);
    let wide = held.iter().rfind(|h| h.packed && of(h).ty.width > 1);
    let columns = held.iter().fold(0, |all, h| all | ((1u8 << of(h).ty.width) - 1) << h.from);
    row(&held[0]) == Some(a.row)
        && wide.and_then(row) == a.second
        && held.iter().any(|h| of(h).ty.scalar == Scalar::F16) == a.half
        && (held[0].packed || a.mask & !columns == 0)
}

#[cfg(test)]
#[path = "params_tests.rs"]
mod tests;
