//! Where the values of a signature go, by shapes the console compiler was asked for.

use super::*;
use crate::clean::{At, Place, Ty};

const HALF: Scalar = Scalar::F16;
const FLOAT: Scalar = Scalar::F32;
const FLAT: Interpolation = Interpolation::Flat;
const SMOOTH: Interpolation = Interpolation::Smooth { perspective: true, at: At::Center };
const CENTROID: Interpolation = Interpolation::Smooth { perspective: true, at: At::Centroid };

fn at(row: u8, column: u8, scalar: Scalar, width: u8, interpolation: Interpolation) -> Parameter {
    let place = Some(Place { row, column });
    Parameter { semantic: Semantic::Named("UV".into()), index: row.into(), ty: Ty { scalar, width }, interpolation, place }
}

/// Values with a row each.
fn rows(all: &[(Scalar, u8, Interpolation)]) -> Vec<Parameter> {
    (0..).zip(all).map(|(row, &(scalar, width, how))| at(row, 0, scalar, width, how)).collect()
}

/// The number and the first channel of the values of each place.
fn short(places: Places) -> Vec<Vec<(u8, u8)>> {
    places.iter().map(|held| held.iter().map(|h| (h.number, h.from)).collect()).collect()
}

/// What the record says of each place: the row of its first value.
fn listed(all: &[(u8, bool, bool)]) -> Vec<Exported> {
    (0..).zip(all).map(|(param, &(row, half, packed))| Exported { row, param, distance: false, half, packed }).collect()
}

#[test]
fn halves_go_to_the_first_place_with_room() {
    let halves = |widths: &[u8]| rows(&widths.iter().map(|&w| (HALF, w, SMOOTH)).collect::<Vec<_>>());
    // The two components of the fourth value fill the place that the third found too small.
    let places = handed_out(&halves(&[2, 4, 3, 2, 1]), true);
    assert_eq!(short(places.clone()), [vec![(0, 0), (1, 1), (3, 3)], vec![(2, 0), (4, 2)]]);
    assert_eq!([0, 1, 2, 3].map(|part| places[0][1].at(part)), [(1, false), (1, true), (2, false), (2, true)]);
    assert_eq!(short(handed_out(&halves(&[1, 1, 1, 1]), true)), [[(0, 0), (1, 1), (2, 2), (3, 3)]]);
    assert_eq!(short(handed_out(&halves(&[4, 4, 4, 2]), true)), [vec![(0, 0), (1, 2)], vec![(2, 0), (3, 2)]]);
    // The second starts right behind the first, whatever its width.
    for (first, from) in [(1, 1), (2, 1), (3, 2)] {
        assert_eq!(short(handed_out(&halves(&[first, 3]), true)), [[(0, 0), (1, from)]]);
    }
    // Without the packing each has its row, and a channel for each component.
    let places = handed_out(&halves(&[2, 4]), false);
    assert_eq!((short(places.clone()), places[1][0].at(3)), (vec![vec![(0, 0)], vec![(1, 0)]], (3, false)));
}

/// The console compiler counts from the start of a place although its first value
/// stands further on, and then writes one value over another.
#[test]
fn the_first_value_of_a_place_stands_at_its_column() {
    let half = |row, column, width| at(row, column, HALF, width, SMOOTH);
    let two = [half(0, 0, 3), half(1, 0, 3)];
    let with = |rest: &[Parameter]| short(handed_out(&[&two[..], rest].concat(), true)).remove(1);
    assert_eq!(with(&[half(0, 3, 1), half(1, 3, 1), half(2, 0, 1)]), [(2, 3), (3, 1), (4, 2)]);
    assert_eq!(with(&[half(0, 3, 1), half(2, 0, 3), half(1, 3, 1)]), [(2, 3), (3, 1), (4, 3)]);
    // It opens the place with the components two to four of its row.
    let all = [half(0, 0, 4), half(1, 0, 1), half(1, 1, 3), half(2, 0, 2)];
    assert_eq!(short(handed_out(&all, true)), [vec![(0, 0), (1, 2), (3, 3)], vec![(2, 1)]]);
}

#[test]
fn halves_share_a_place_only_with_their_own_interpolation() {
    let all = rows(&[(HALF, 2, SMOOTH), (HALF, 2, CENTROID), (FLOAT, 1, SMOOTH), (HALF, 2, SMOOTH), (HALF, 2, CENTROID)]);
    assert_eq!(short(handed_out(&all, true)), [vec![(0, 0), (3, 1)], vec![(1, 0), (4, 1)], vec![(2, 0)]]);
}

#[test]
fn other_values_keep_their_row_and_columns() {
    let all = [
        at(0, 0, Scalar::U16, 1, FLAT),
        at(0, 1, HALF, 1, FLAT),
        at(0, 2, Scalar::U16, 2, FLAT),
        at(1, 0, Scalar::U32, 2, FLAT),
        at(1, 2, FLOAT, 1, FLAT),
        at(2, 0, HALF, 1, SMOOTH),
    ];
    // A row is one place, and one for each type where halves are packed.
    assert_eq!(short(handed_out(&all[..5], true)), [vec![(0, 0), (1, 1), (2, 2)], vec![(3, 0), (4, 2)]]);
    let places = [vec![(0, 0), (2, 2)], vec![(1, 1)], vec![(3, 0)], vec![(4, 2)], vec![(5, 0)]];
    assert_eq!(short(handed_out(&all, true)), places);
    // The position has no place.
    let place = Parameter { semantic: Semantic::Position, ..at(0, 0, FLOAT, 4, SMOOTH) };
    assert_eq!(short(handed_out(&[place, at(1, 0, FLOAT, 4, SMOOTH)], true)), [[(1, 0)]]);
}

#[test]
fn the_record_says_whether_halves_are_packed() {
    let all = rows(&[(HALF, 2, SMOOTH), (HALF, 3, SMOOTH)]);
    let places = given(&all, &listed(&[(0, true, true)])).unwrap();
    assert_eq!((short(places.clone()), places[0][0].packed), (vec![vec![(0, 0), (1, 1)]], true));
    let places = given(&all, &listed(&[(0, true, false), (1, true, false)])).unwrap();
    assert_eq!((short(places.clone()), places[0][0].packed), (vec![vec![(0, 0)], vec![(1, 0)]], false));
    let why = given(&all, &listed(&[(1, true, true)])).unwrap_err();
    assert_eq!(why.name(), "exports in another order than the signature");
    // Of a first value of one component it says nothing: they are packed.
    let all = [at(0, 0, HALF, 1, SMOOTH), at(0, 1, HALF, 3, SMOOTH)];
    assert_eq!(short(given(&all, &listed(&[(0, true, false)])).unwrap()), [[(0, 0), (1, 1)]]);
}

#[test]
fn a_pixel_leaves_out_what_it_does_not_read() {
    let of = |row, second, half| Attribute { row, mask: 1, second, half, by_vertex: false };
    let all = rows(&[(HALF, 4, SMOOTH), (FLOAT, 3, SMOOTH), (HALF, 4, SMOOTH), (HALF, 4, SMOOTH), (FLOAT, 1, SMOOTH)]);
    let places = |listed: &[Attribute]| read(&all, listed).map(short);
    assert_eq!(places(&[of(3, Some(3), true), of(4, None, false)]).unwrap(), [[(3, 0)], [(4, 0)]]);
    // They stand in the order of what is read of them.
    assert_eq!(places(&[of(4, None, false), of(0, Some(2), true)]).unwrap(), [vec![(4, 0)], vec![(0, 0), (2, 2)]]);
    let why = places(&[of(0, Some(1), true)]).unwrap_err();
    assert_eq!(why.name(), "attributes in another order than the signature");
}

#[test]
fn a_place_of_a_pixel_is_known_by_its_first_and_its_last_wide_value() {
    let of = |row, second| Attribute { row, mask: 1, second, half: true, by_vertex: false };
    let all = rows(&[(HALF, 4, SMOOTH), (HALF, 1, SMOOTH), (HALF, 4, SMOOTH)]);
    let places = read(&all, &[of(0, Some(0)), of(2, Some(2))]).unwrap();
    assert_eq!(short(places), [vec![(0, 0), (1, 2)], vec![(2, 0)]]);
    // Single halves stand one to a channel, and in one place all the same.
    let all = rows(&[(HALF, 1, SMOOTH), (FLOAT, 1, SMOOTH), (HALF, 1, SMOOTH)]);
    assert_eq!(short(read(&all, &[of(0, None)]).unwrap()), [[(0, 0), (2, 1)]]);
    // Of two places of one row the components tell.
    let all = [at(0, 0, FLOAT, 1, FLAT), at(1, 0, HALF, 1, SMOOTH), at(0, 1, Scalar::U32, 2, FLAT)];
    let flat = |mask| Attribute { row: 0, mask, second: None, half: false, by_vertex: true };
    assert_eq!(short(read(&all, &[of(1, None), flat(0b100)]).unwrap()), [[(1, 0)], [(2, 1)]]);
    assert!(read(&all, &[flat(0b1000)]).is_err());
}
