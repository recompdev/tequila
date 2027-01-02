#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "../../tests/common/stages.rs"]
mod stages;

use super::*;
use crate::clean::{Place, check, text};
use stages::{between, named, parameter};

fn vertex(outputs: Vec<Parameter>) -> Interface {
    Interface { outputs, ..Interface::default() }
}

fn number(row: u8, column: u8) -> Parameter {
    parameter(Semantic::PrimitiveId, 0, Ty::U32, Interpolation::Flat, Some((row, column)))
}

#[test]
fn a_rectangle_hands_on_what_the_vertex_program_gives() {
    let given = vertex(between());
    let p = rectangles(&given, None).unwrap();
    assert_eq!(check::check(&p), Ok(()), "{}", text::print(&p));
    assert_eq!((&p.interface.inputs, &p.interface.outputs), (&given.outputs, &given.outputs));
    // The number of the rectangle, where the pixel program looks for it.
    let pixel = Interface { inputs: vec![number(3, 3)], ..Interface::default() };
    let p = rectangles(&given, Some(&pixel)).unwrap();
    assert_eq!(check::check(&p), Ok(()), "{}", text::print(&p));
    assert_eq!(p.interface.outputs.last().unwrap().place, Some(Place { row: 3, column: 3 }));
}

#[test]
fn a_rectangle_that_cannot_be_made_is_refused() {
    let refused = |outputs: Vec<Parameter>, inputs: Vec<Parameter>| {
        let pixel = Interface { inputs, ..Interface::default() };
        rectangles(&vertex(outputs), Some(&pixel)).unwrap_err()
    };
    assert!(refused(between()[1..].to_vec(), vec![]).contains("whole position"));
    let mut lost = between();
    lost[1].place = None;
    assert!(refused(lost, vec![]).contains("has no place"));
    // On a value of the vertex, and beside one that is not flat.
    for place in [(3, 0), (2, 3)] {
        assert!(refused(between(), vec![number(place.0, place.1)]).contains("shares its place"));
    }
}

/// The pixel program alone may say that a value is flat.
#[test]
fn a_value_is_flat_where_either_side_says_so() {
    let sums = |inputs: Vec<Parameter>| {
        let pixel = Interface { inputs, ..Interface::default() };
        let p = rectangles(&vertex(between()), Some(&pixel)).unwrap();
        p.values.iter().filter(|d| d.op == Op::FloatAdd).count()
    };
    // Position, two of `TEXCOORD0`, two halves of `TEXCOORD1`, `SCREEN`.
    assert_eq!(sums(vec![]), 2 * (4 + 2 + 2 + 1));
    assert_eq!(sums(vec![named("texcoord", 1, stages::HALF2, Interpolation::Flat, 4, 0)]), 2 * (4 + 2 + 1));
}
