//! Bit fields whose place moves.

use super::*;

/// `s_bfe_u32 s7, s4, s6` where `s6` is what `place` made of the place, with a
/// width of `n`.
fn field(n: u32, place: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let own = [s1("s_bitset1_b32", 6, 128 + n), s2("s_bfe_u32", 7, 4, 6)];
    place.iter().cloned().chain(own).collect()
}

#[test]
fn a_byte_picked_by_a_counter_is_picked_by_its_low_bits() {
    // `for (int i = 0; i != 9; i += step) sum += group.x >> i % 4 * 8 & 255`
    let text = |step: u32| {
        let turn = [
            field(
                19,
                &[
                    s2("s_ashr_i32", 6, 5, 128 + 31),
                    s2("s_lshr_b32", 6, 6, 128 + 30),
                    s2("s_add_i32", 6, 5, 6),
                    [s2("s_and_b32", 6, 6, 255), vec![0x1FFF_FFFC]].concat(),
                    s2("s_sub_i32", 6, 5, 6),
                    s2("s_lshl_b32", 6, 6, 128 + 3),
                ],
            ),
            vec![s2("s_add_u32", 9, 9, 7), s2("s_add_i32", 5, 5, step), compare("s_cmp_lg_u32", 5, 128 + 9)],
        ]
        .concat();
        let size = turn.iter().flatten().count() as i16;
        let lines = [
            vec![s1("s_mov_b32", 5, 128), s1("s_mov_b32", 9, 128)],
            turn,
            vec![jump("s_cbranch_scc1", -(size + 1)), v1("v_mov_b32", 2, 9)],
        ];
        read(&writes(&lines.concat()), vec![out()]).unwrap()
    };
    let up = text(128 + 1);
    has(&up, &["& 3) << 3)) & 255"]);
    // Counted down, its high bits reach the width.
    let down = text(193);
    assert!(!down.contains("& 3)") && down.contains("127"), "{down}");
}

#[test]
fn a_place_that_nothing_is_known_of_moves_the_width_too() {
    let lines = [field(17, &[s2("s_lshl_b32", 6, 4, 128 + 1)]), vec![v1("v_mov_b32", 2, 7)]].concat();
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["= group.x << 1;", ">> 16 & 127;", "group.x >> v0;", "< 32 ?"]);
}
