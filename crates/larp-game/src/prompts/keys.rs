//! The pictures of keyboard keys and the mouse, drawn by Kole; AeroWeak drew the
//! keys and the wheel pictures that Kole's set has none of ([`art`]).
//!
//! They are drawn in layers as `super::playstation`'s are: a black edge, then
//! the white face with the lettering cut out of it. What a mouse picture points
//! at is an orange layer. An icon of a whole direction pad or stick shows its
//! four keys as they lie on the keyboard, those not asked for in grey.

use larp_core::pad::PadControl;
use larp_formats::gfx::{Contour, Edge, Point};

use super::playstation::{BLACK, GREY, Layer, WHITE, layer, outlines};

mod art;

/// The part of a mouse picture that is to be used.
const ORANGE: [u8; 4] = [0xF9, 0x73, 0x16, 0xFF];

/// The keys of a group: up, left, down and right, each the corner of its edge.
const PLACES: [(i32, i32); 4] = [(440, 220), (20, 640), (440, 640), (860, 640)];
/// A key's side in a group, its corner's radius, and how far its face is from its edge.
const SIDE: i32 = 400;
const RADIUS: i32 = 90;
const RIM: i32 = 40;
/// The size of a key's lettering in a group, as a part of its own; an arrow alone is
/// smaller on its key than a letter.
const LETTERING: f64 = 1.0 / 3.0;
const ARROW: f64 = 0.41;
/// The names that fit there: an aircraft's usual pitch keys.
const NAMES: [&str; 4] = ["Shift", "LShift", "RShift", "Ctrl"];

/// The picture for a control's or a few controls' `labels` (`super::key_label`), back to
/// front; `None` where there is none for them.
pub(super) fn picture(controls: &[PadControl], labels: &[&str]) -> Option<Vec<Layer>> {
    match labels {
        [label] => key(label).or_else(|| drawing(label)),
        _ => group(controls, labels),
    }
}

/// A key's cap and lettering.
fn found(label: &str) -> Option<(usize, &'static str)> {
    art::KEYS.iter().find(|(of, ..)| *of == label).map(|&(_, cap, lettering)| (cap, lettering))
}

fn key(label: &str) -> Option<Vec<Layer>> {
    let (cap, lettering) = found(label)?;
    let (edge, face) = art::CAPS[cap];
    Some(vec![layer(BLACK, &[edge])?, layer(WHITE, &[face, lettering])?])
}

fn drawing(label: &str) -> Option<Vec<Layer>> {
    let (_, drawn) = art::DRAWINGS.iter().find(|(of, _)| *of == label)?;
    let mut layers = vec![layer(BLACK, &[drawn.edge])?, layer(WHITE, &[drawn.face])?];
    if !drawn.orange.is_empty() {
        layers.push(layer(ORANGE, &[drawn.orange])?);
    }
    Some(layers)
}

/// Where in [`PLACES`] a control of a direction pad or stick is.
fn place(control: PadControl) -> Option<usize> {
    use PadControl as C;
    match control {
        C::Up | C::LeftStickUp | C::RightStickUp => Some(0),
        C::Left | C::LeftStickLeft | C::RightStickLeft => Some(1),
        C::Down | C::LeftStickDown | C::RightStickDown => Some(2),
        C::Right | C::LeftStickRight | C::RightStickRight => Some(3),
        _ => None,
    }
}

/// The keys of several directions, each with one character or one of [`NAMES`]: more
/// has no room.
fn group(controls: &[PadControl], labels: &[&str]) -> Option<Vec<Layer>> {
    if controls.len() != labels.len() {
        return None;
    }
    let mut letterings: [Option<Vec<Contour>>; 4] = [const { None }; 4];
    for (&control, label) in controls.iter().zip(labels) {
        let at = place(control)?;
        let mut characters = label.chars();
        let scale = match (characters.next()?, characters.next()) {
            ('\u{2190}'..='\u{2193}', None) => ARROW,
            (_, None) => LETTERING,
            _ if NAMES.contains(label) => LETTERING,
            _ => return None,
        };
        let (x, y) = PLACES[at];
        let middle = |corner: i32| f64::from(corner + SIDE / 2);
        #[expect(clippy::cast_possible_truncation, reason = "a position inside one icon cell")]
        let smaller = |of: i32, corner: i32| ((f64::from(of) - 640.0) * scale + middle(corner)).round() as i32;
        let lettering = outlines(found(label)?.1)?;
        let small = lettering.iter().map(|one| one.map(|p: Point| Point { x: smaller(p.x, x), y: smaller(p.y, y) })).collect();
        // Two controls of one place are no group.
        if letterings[at].replace(small).is_some() {
            return None;
        }
    }
    let mut layers = vec![(BLACK, Vec::new()), (WHITE, Vec::new()), (GREY, Vec::new())];
    for (&(x, y), lettering) in PLACES.iter().zip(letterings) {
        layers[0].1.push(square(x, y, SIDE, RADIUS));
        let face = square(x + RIM, y + RIM, SIDE - 2 * RIM, RADIUS - RIM / 2);
        layers[if lettering.is_some() { 1 } else { 2 }].1.push(face);
        layers[1].1.extend(lettering.into_iter().flatten());
    }
    layers.retain(|(_, outlines)| !outlines.is_empty());
    Some(layers)
}

/// A rounded square, clockwise, from its corner at `x`, `y`.
fn square(x: i32, y: i32, side: i32, radius: i32) -> Contour {
    let point = |right, down| Point { x: x + right, y: y + down };
    let corner = |control, to| Edge::Curve { control, to };
    let far = side - radius;
    Contour {
        start: point(radius, 0),
        edges: vec![
            Edge::Line(point(far, 0)),
            corner(point(side, 0), point(side, radius)),
            Edge::Line(point(side, far)),
            corner(point(side, side), point(far, side)),
            Edge::Line(point(radius, side)),
            corner(point(0, side), point(0, far)),
            Edge::Line(point(0, radius)),
            corner(point(0, 0), point(radius, 0)),
        ],
    }
}

#[cfg(test)]
mod tests {
    use larp_core::pad::PadControl as C;
    use larp_formats::gfx::{self, Contour};

    use super::super::playstation::tests::turns;
    use super::super::{ICONS, input_labels, key_label};
    use super::{BLACK, GREY, Layer, ORANGE, WHITE, art, picture};

    const PAD: [C; 4] = [C::Up, C::Down, C::Left, C::Right];

    /// The colour a picture shows at a point of its cell.
    fn colour(layers: &[Layer], x: f64, y: f64) -> Option<[u8; 4]> {
        layers.iter().rev().find(|(_, outlines)| turns(outlines, [x, y]) != 0).map(|(rgba, _)| *rgba)
    }

    #[test]
    fn every_label_has_a_picture() {
        let labels: Vec<&str> = (0..=u8::MAX).filter_map(key_label).chain(["Mouse", "M\u{2191}", "M\u{2193}", "M\u{2190}", "M\u{2192}"]).collect();
        for label in &labels {
            assert!(picture(&[C::A], &[label]).is_some(), "{label}");
        }
        // And each picture a key that shows it.
        for label in art::KEYS.iter().map(|k| k.0).chain(art::DRAWINGS.iter().map(|d| d.0)) {
            assert!(labels.contains(&label), "{label}");
        }
        assert!(picture(&[C::A], &["?"]).is_none());
    }

    #[test]
    fn every_layer_is_closed_in_the_cell_and_fills_each_point_once() {
        let mut pictures: Vec<(&str, Vec<Layer>)> = art::KEYS
            .iter()
            .map(|k| k.0)
            .chain(art::DRAWINGS.iter().map(|d| d.0))
            .map(|label| (label, picture(&[C::A], &[label]).unwrap()))
            .collect();
        pictures.push(("group", picture(&PAD, &["\u{2191}", "\u{2193}", "\u{2190}", "\u{2192}"]).unwrap()));
        pictures.push(("letters", picture(&PAD, &["W", "S", "A", "D"]).unwrap()));
        pictures.push(("wide", picture(&PAD[..2], &["W", "M"]).unwrap()));
        pictures.push(("pitch", picture(&PAD, &["Shift", "Ctrl", "A", "D"]).unwrap()));
        pictures.push(("pitch, one side", picture(&PAD[..2], &["LShift", "RShift"]).unwrap()));
        for (label, layers) in pictures {
            assert_eq!((layers[0].0, layers[1].0), (BLACK, WHITE), "{label}");
            for (rgba, outlines) in layers {
                assert!(gfx::shape(1, rgba, &outlines).is_some(), "{label}");
                assert!(outlines.iter().flat_map(Contour::points).all(|p| (0..=1280).contains(&p.x) && (0..=1280).contains(&p.y)), "{label}");
                for (x, y) in (7..1280).step_by(41).flat_map(|x| (7..1280).step_by(41).map(move |y| (x, y))) {
                    let turns = turns(&outlines, [f64::from(x), f64::from(y)]);
                    assert!((0..=1).contains(&turns), "{label} at {x} {y}: {turns}");
                }
            }
        }
    }

    #[test]
    fn a_keys_lettering_is_cut_out_of_its_white_cap() {
        let e = picture(&[C::Y], &["E"]).unwrap();
        // The black edge, the white face, the letter's stem, and nothing past the corner.
        assert_eq!(colour(&e, 640.0, 75.0), Some(BLACK));
        assert_eq!(colour(&e, 640.0, 200.0), Some(WHITE));
        assert_eq!(colour(&e, 500.0, 640.0), Some(BLACK));
        assert_eq!(colour(&e, 60.0, 60.0), None);
        // A mouse button is orange, the other is not.
        let [left, right] = ["LMB", "RMB"].map(|label| picture(&[C::RightTrigger], &[label]).unwrap());
        let shown = |layers: &[Layer], side: std::ops::Range<i32>| {
            side.flat_map(|x| (0..32).map(move |y| (x, y))).any(|(x, y)| colour(layers, f64::from(x * 40), f64::from(y * 40)) == Some(ORANGE))
        };
        assert_eq!([shown(&left, 0..15), shown(&left, 17..32)], [true, false]);
        assert_eq!([shown(&right, 0..15), shown(&right, 17..32)], [false, true]);
    }

    #[test]
    fn shift_has_its_name_under_its_arrow() {
        // The arrow alone was taken for the up key's.
        for label in ["Shift", "LShift", "RShift"] {
            let layers = picture(&[C::A], &[label]).unwrap();
            let named = (0..128).filter(|x| colour(&layers, f64::from(x * 10), 950.0) == Some(BLACK)).count();
            assert!(named > 20, "{label}: {named}");
        }
    }

    #[test]
    fn a_group_has_its_keys_where_the_keyboard_does() {
        // The upper left of each face, clear of the lettering: up, left, down, right.
        let faces = |controls: &[C], labels: &[&str]| {
            let layers = picture(controls, labels).unwrap();
            [(520.0, 290.0), (100.0, 710.0), (520.0, 710.0), (940.0, 710.0)].map(|(x, y)| colour(&layers, x, y).unwrap())
        };
        assert_eq!(faces(&PAD, &["W", "S", "A", "D"]), [WHITE; 4]);
        assert_eq!(faces(&[C::Up, C::Down], &["\u{2191}", "\u{2193}"]), [WHITE, GREY, WHITE, GREY]);
        assert_eq!(faces(&[C::Left, C::Right], &["\u{2190}", "\u{2192}"]), [GREY, WHITE, GREY, WHITE]);
        // The whole pad has only two shapes in the title.
        assert_eq!(picture(&PAD, &["W", "S", "A", "D"]).unwrap().len(), 2);
        // The I lies on the up key: its stem is in the middle.
        let layers = picture(&PAD, &["I", "K", "J", "L"]).unwrap();
        assert_eq!(colour(&layers, 640.0, 420.0), Some(BLACK));
        // An aircraft's stick: the names of its pitch keys are inside their faces.
        let layers = picture(&PAD, &["Shift", "Ctrl", "A", "D"]).unwrap();
        assert_eq!(faces(&PAD, &["Shift", "Ctrl", "A", "D"]), [WHITE; 4]);
        for name in super::NAMES {
            let of = |names: [&str; 2]| picture(&PAD[..2], &names).unwrap().swap_remove(1).1;
            let (named, face) = (of([name, "I"]), of(["I", "I"])[0].clone());
            let inside = |p: larp_formats::gfx::Point| (480..=800).contains(&p.x) && (260..=580).contains(&p.y);
            let upper: Vec<_> = named.iter().filter(|one| one.points().all(|p| p.y < 620)).collect();
            assert!(upper.len() > 1 && upper.iter().all(|one| one.points().all(inside)) && *upper[0] == face, "{name}");
        }
        assert_eq!(layers.len(), 2);
        // No room for longer names, no place for other buttons, none twice.
        assert!(picture(&PAD, &["Num8", "Num2", "Num4", "Num6"]).is_none());
        assert!(picture(&[C::A, C::B], &["E", "F"]).is_none());
        assert!(picture(&[C::Up, C::LeftStickUp], &["E", "F"]).is_none());
        assert!(picture(&PAD, &["W", "S"]).is_none());
    }

    #[test]
    fn every_icon_of_the_stand_in_pad_has_a_picture_its_shapes_can_hold() {
        for &(number, controls) in ICONS {
            let layers = picture(controls, &input_labels(controls).unwrap()).unwrap();
            // The title's shapes in each still icon.
            let shapes = match number {
                8 | 9 => 2,
                10 | 11 | 35 | 37 => 4,
                16 | 25 => 5,
                _ => 3,
            };
            assert!(layers.len() <= shapes, "icon {number}");
        }
    }
}
