//! What two halves to a dword are declared as ([`super::pack_elements`]).

use super::{pack_elements, packs, with_packed_halves};
use crate::emit::container::SigElement;

fn value(name: &str, index: u32, kind: u8, row: u32, col: u8, cols: u8, usage: u8, half: bool) -> SigElement {
    SigElement { name: name.to_owned(), index, kind, comp: 9, interp: 2, row: Some(row), col, cols, usage, half }
}

fn elements() -> Vec<SigElement> {
    vec![
        value("SV_Position", 0, 3, 0, 0, 4, 0b1111, false),
        value("TEXCOORD", 0, 0, 1, 0, 3, 0b111, false),
        value("COLOR", 0, 0, 2, 0, 4, 0b1000, true),
        value("COLOR", 1, 0, 3, 0, 3, 0b011, true),
        value("TEXCOORD", 1, 0, 1, 3, 1, 0b1, true),
    ]
}

#[test]
fn two_halves_become_a_column_of_an_element_that_is_not_weighed() {
    let mut all = elements();
    with_packed_halves(|| pack_elements(&mut all));
    let of = |e: &SigElement| (e.row.unwrap(), e.col, e.cols, e.usage, e.comp, e.interp);
    // Whole values stay as they are, those of halves are uint and constant.
    assert_eq!(of(&all[0]), (0, 0, 4, 0b1111, 9, 2));
    assert_eq!(of(&all[1]), (1, 0, 3, 0b111, 9, 2));
    assert_eq!(of(&all[2]), (2, 0, 2, 0b10, 5, 1));
    assert_eq!(of(&all[3]), (3, 0, 2, 0b01, 5, 1));
    // It lay beside a value that the card weighs, and has a register of its own now.
    assert_eq!(of(&all[4]), (4, 0, 1, 0b1, 5, 1));
}

#[test]
fn nothing_is_packed_unless_it_is_asked_for() {
    let mut all = elements();
    assert!(!all.iter().any(packs));
    pack_elements(&mut all);
    let of = |e: &SigElement| (e.row, e.col, e.cols, e.usage, e.comp, e.interp);
    assert!(all.iter().map(of).eq(elements().iter().map(of)));
    assert_eq!(with_packed_halves(|| all.iter().filter(|e| packs(e)).count()), 3);
}
