//! Vertex programs: what they start with and what they give back.

use super::*;
use crate::clean::{Clean, Input, Op, Stage, Stmt};

const FETCH: u32 = 0xBE84_2104;
const END: u32 = 0xBF81_0000;
const POINT: Element = (1, 0, 1, Some(0), [0, 3], [0, FLOAT, 0]);
const PLACE: Element = (1, 0, 1, Some(0), [0, 4], [3, FLOAT, 4]);

/// `exp` of four registers.
fn exports(target: u32, regs: [u32; 4]) -> [u32; 2] {
    let done = u32::from(target == 12) << 11;
    [0xF800_000F | done | target << 4, regs[0] | regs[1] << 8 | regs[2] << 16 | regs[3] << 24]
}

/// A program that finds its point in v4 to v6; v8 is 0 and v9 is 1.
fn read(rows: &[[u8; 6]], outputs: &[Element], exported: &[[u32; 2]]) -> Result<Clean, Refused> {
    crate::read::program(&bytes(rows, outputs, exported))
}

fn bytes(rows: &[[u8; 6]], outputs: &[Element], exported: &[[u32; 2]]) -> Vec<u8> {
    let mut r = Bytes(vec![0; 0x18C]);
    r.word(0xC4, 1).put(0x24, &[6, 0, 0b0111, 4, 2]).word(0x188, rows.len() as u32).put(0xC8, &rows.concat());
    let code = [&[FETCH, 0x7E10_0280, 0x7E12_02F2], exported.as_flattened(), &[END]].concat();
    of_stage(0x28, &code, &r, &[POINT], outputs)
}

/// What output `n` gets, word by word.
fn given(p: &Clean, n: u8) -> Vec<Op> {
    let line = |s: &&Stmt| matches!(s, Stmt::Do(v) if p.def(*v).op == Op::Output(n));
    let Some(Stmt::Do(v)) = p.body(p.main).iter().find(line) else { panic!("{p:?}") };
    let whole = p.def(p.def(*v).args[0]);
    match whole.op {
        Op::Vector => whole.args[..usize::from(whole.ty.width)].iter().map(|&a| p.def(a).op).collect(),
        one => vec![one],
    }
}

fn point(part: u8) -> Op {
    Op::Input(Input::Parameter { number: 0, part })
}

#[test]
fn a_vertex_reads_its_rows_and_gives_its_place() {
    let uv: Element = (1, 0, 1, Some(1), [0, 2], [0, FLOAT, 2]);
    let p = read(&[[6, 1, 0, 0, 0, 0]], &[PLACE, uv], &[exports(12, [4, 5, 6, 9]), exports(32, [5, 4, 8, 9])]).unwrap();
    assert_eq!(p.stage, Stage::Vertex);
    assert_eq!(given(&p, 0), [point(0), point(1), point(2), Op::Constant(0x3F80_0000)]);
    // The 0 and 1 behind the two words are the compiler's.
    assert_eq!(given(&p, 1), [point(1), point(0)]);
}

/// `v3` holds the instance's number, and nothing where the source has none.
#[test]
fn a_number_the_source_does_not_have_is_an_empty_register() {
    let p = read(&[], &[PLACE], &[exports(12, [4, 5, 3, 9]), exports(32, [8, 8, 8, 9])]).unwrap();
    assert_eq!(given(&p, 0)[..2], [point(0), point(1)]);
    assert!(p.values.iter().any(|d| d.op == Op::Undefined));
}

#[test]
fn a_position_alone_still_exports_a_row_of_nothing() {
    let p = read(&[], &[PLACE], &[exports(12, [4, 5, 6, 9]), exports(32, [8, 8, 8, 9])]).unwrap();
    assert_eq!(p.body(p.main).iter().filter(|s| matches!(s, Stmt::Do(_))).count(), 1);
}

#[test]
fn a_distance_is_said_once_and_has_to_agree() {
    let clip: Element = (1, 0, 1, Some(1), [0, 1], [6, FLOAT, 2]);
    let of = |row| read(&[[7, 1, 0, 0, 0, 0]], &[PLACE, clip], &[exports(12, [4, 5, 6, 9]), exports(13, [4, 8, 8, 9]), row]);
    assert_eq!(given(&of(exports(32, [4, 8, 8, 9])).unwrap(), 1), [point(0)]);
    let why = of(exports(32, [5, 8, 8, 9])).unwrap_err().name();
    assert_eq!(why, "a clip distance that is not the value of the vertex");
}

#[test]
fn halves_of_an_export_go_to_their_rows() {
    // Row 1 is packed with row 2: `v4` holds x and y of the first, `v5` its z,
    // `v6` x and y of the second.
    let of = |row: u8, width: u8| -> Element { (1, u32::from(row) - 1, 1, Some(row), [0, width], [0, HALF, 2]) };
    let p = read(&[[6, 1, 0, 1, 0, 3]], &[PLACE, of(1, 3), of(2, 2)], &[exports(12, [4, 5, 6, 9]), exports(32, [4, 5, 6, 8])]).unwrap();
    let halves = |n: u8| -> Vec<Op> {
        let line = |s: &&Stmt| matches!(s, Stmt::Do(v) if p.def(*v).op == Op::Output(n));
        let Some(Stmt::Do(v)) = p.body(p.main).iter().find(line) else { panic!("{p:?}") };
        let bottom = |mut a: crate::clean::Value| {
            while !matches!(p.def(a).op, Op::Input(_)) {
                a = p.def(a).args[0];
            }
            p.def(a).op
        };
        let whole = p.def(p.def(*v).args[0]);
        whole.args[..2].iter().map(|&a| bottom(a)).collect()
    };
    assert_eq!((halves(1), halves(2)), (vec![point(0); 2], vec![point(2); 2]));
}

/// The other half of a register stays, and only the half that is named goes to
/// group memory.
#[test]
fn a_half_goes_to_group_memory_and_comes_back_alone() {
    let ds = |op: u32, regs: u32| [0xD800_0002 | op << 18, regs];
    // The high half of `v4` to byte 2; back to all of `v5`, to the high half of
    // `v6` and to the low half of `v4`.
    let lines = [ds(0xA1, 0x0408), ds(0x3C, 0x0500_0008), ds(0xA7, 0x0600_0008), ds(0xA6, 0x0400_0008)];
    let p = read(&[], &[PLACE], &[&lines[..], &[exports(12, [5, 6, 4, 9])]].concat()).unwrap();
    let text = crate::clean::text::print(&p);
    let body: Vec<&str> = text.lines().skip_while(|l| *l != "{").map(|l| l.split(" @").next().unwrap_or(l).trim()).collect();
    let read = "Access({ at: Bytes(2), what: Load { mask: 1 } }) : u16";
    let expected = [
        "%2 = Bits %0 : u32",
        "%3 = Half(1) %2 : u16",
        "do Access({ at: Bytes(2), what: Store { mask: 1, data: %3 } }) : u32",
        &format!("%4 = {read}"),
        "%5 = PackHalves %4 0us : u32",
        &format!("%6 = {read}"),
        "%7 = Bits %1 : u32",
        "%8 = Half(0) %7 : u16",
        "%9 = PackHalves %8 %6 : u32",
        &format!("%10 = {read}"),
        "%11 = Half(1) %2 : u16",
        "%12 = PackHalves %10 %11 : u32",
    ];
    assert_eq!(body[1..13], expected, "{text}");
}

/// A shift of 64 bits by a number that only the run knows: past 31 the low
/// word is the high one's.
#[test]
fn a_shift_of_two_words_moves_bits_from_one_to_the_other() {
    // `v_lshlrev_b64 v[2:3], v4, v[5:6]`, and of a 1 to `v[10:11]`.
    let shift = |to: u32, by: u32, of: u32| [0xD6FF_0000 | to, 256 + by | of << 9];
    let lines = [shift(2, 4, 256 + 5), shift(10, 4, 129)];
    let two: Element = (1, 0, 1, Some(1), [0, 2], [0, FLOAT, 2]);
    let code = [&lines[..], &[exports(12, [2, 3, 8, 9]), exports(32, [10, 11, 8, 9])]].concat();
    let p = read(&[[6, 1, 0, 0, 0, 0]], &[PLACE, two], &code).unwrap();
    let text = crate::clean::text::print(&p);
    let made = |v: &str| {
        let line = text.lines().find_map(|l| l.trim().strip_prefix(&format!("{v} = "))).expect(v);
        line.split(" : ").next().unwrap_or(line).to_string()
    };
    let expected = [
        ("%4", "And %3 32u"),
        ("%5", "Compare(IntNe) %4 0u"),
        ("%7", "ShiftLeft %6 %3"),
        ("%8", "Select %5 0u %7"),
        ("%10", "ShiftLeft %9 %3"),
        ("%11", "ShiftRight %6 1u"),
        ("%12", "Not %3"),
        ("%13", "ShiftRight %11 %12"),
        ("%14", "Or %10 %13"),
        ("%15", "Select %5 %7 %14"),
        ("%18", "ShiftLeft 1u %3"),
        ("%19", "Select %17 0u %18"),
        ("%20", "Select %17 %18 0u"),
    ];
    for (v, line) in expected {
        assert_eq!(made(v), line, "{text}");
    }
    // The same lines in numbers.
    for (low, high) in [(1u32, 0u32), (0x8000_0001, 0x4000_0002), (u32::MAX, u32::MAX)] {
        for by in 0..64u32 {
            let moved = low << (by & 31);
            let near = high << (by & 31) | low >> 1 >> (!by & 31);
            let both = if by & 32 != 0 { [0, moved] } else { [moved, near] };
            let whole = (u64::from(high) << 32 | u64::from(low)) << by;
            assert_eq!(both, [whole as u32, (whole >> 32) as u32], "{by}");
        }
    }
}

/// The first line that is not read stops a program; the tool asks for the others
/// too. What nobody needs is no reason, nor what only follows from another.
#[test]
fn all_reasons_are_named_once() {
    let ds = |op: u32, regs: u32| [0xD800_0000 | op << 18, regs];
    let lines = [
        // `ds_read_u8 v5` is needed, `ds_read_i8 v7` is not.
        ds(0x3A, 0x0500_0008),
        ds(0x39, 0x0700_0008),
        // A sum of what is not known, and a line that is not read with it.
        [0x4A0C_0B05, 0x7E00_0000 | 5 << 17 | 1 << 9 | 5 | 256],
        ds(0x3A, 0x0500_0006),
        ds(0x1E, 0x0000_0506),
        exports(12, [5, 6, 8, 9]),
    ];
    let whole = bytes(&[], &[PLACE], &lines);
    let names: Vec<String> = crate::read::causes(&whole).iter().map(Refused::name).collect();
    assert_eq!(names, ["the group memory line ds_read_u8", "the group memory line ds_write_b8"]);
    assert_eq!(crate::read::program(&whole).unwrap_err().name(), names[0]);
    assert!(crate::read::causes(&bytes(&[], &[PLACE], &[exports(12, [4, 5, 6, 9])])).is_empty());
}

/// Behind a line that is not known the others of its kind are named, and
/// nothing that only follows from their absence.
#[test]
fn all_unknown_instructions_are_named() {
    // `v_swaprel_b32 v5, v6` twice, `s_getreg_b32 s0`, and a group memory line that is not read.
    let swap = 0x7E00_0000 | 5 << 17 | 0x68 << 9 | 256 + 6;
    let lines = [[swap, swap], [0xB900_0001, 0xBF80_0000], [0xD800_0000 | 0x3A << 18, 0x0500_0008], exports(12, [5, 6, 8, 9])];
    let whole = bytes(&[], &[PLACE], &lines);
    let names: Vec<String> = crate::read::causes(&whole).iter().map(Refused::name).collect();
    assert_eq!(names, ["v_swaprel_b32", "s_getreg_b32"]);
    assert_eq!(crate::read::program(&whole).unwrap_err().name(), names[0]);
}
