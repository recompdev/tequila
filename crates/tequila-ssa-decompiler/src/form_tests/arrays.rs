//! Arrays a program keeps in registers.

use super::*;

const M0: u32 = 124;

/// The program: v4 to v12 hold the thread's number plus their own, and v2 is
/// what `asked` makes of them with the row of the thread, `v0 * 4`, in M0. Each
/// lane asks for its own row, in a loop over the lanes.
fn rows(asked: Vec<u32>) -> String {
    let filled = |k: u32| v2("v_add_nc_u32", k, 128 + k, 0);
    let row = v2("v_lshlrev_b32", 1, 128 + 2, 0);
    let lines = [(4..=12).map(filled).collect(), vec![row], turns(&[s1("s_mov_b32", M0, 4), asked])].concat();
    read(&writes(&[lines, vec![v2("v_add_nc_u32", 2, V + 8, 2)]].concat()), vec![out()]).unwrap()
}

/// Only every fourth register behind the first is an element: no compare with
/// the numbers of those between them, or with those of the registers in front.
#[test]
fn a_row_of_a_matrix_is_picked_among_the_rows() {
    let read = rows(v1("v_movrels_b32", 2, V + 4));
    assert!(!read.contains("for (;;)"), "{read}");
    assert_eq!(read.matches(" == ").count(), 2, "{read}");
    has(&read, &[" == 8 ? ", " == 4 ? "]);
}

/// The same where an element is written: the others keep what they had, and v5
/// is none of them.
#[test]
fn a_register_between_two_rows_is_not_written() {
    let written = rows(v1("v_movreld_b32", 4, V + 5));
    assert_eq!(written.matches(" == ").count(), 1, "{written}");
    has(&written, &[" == 4 ? "]);
}
