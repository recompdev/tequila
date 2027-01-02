//! Small programs in console code, each with one form of the console compiler,
//! and the text they become.

use crate::read::container::{Kind, Native, Param, Root, Used};
use crate::read::gfx10::opcodes::{DS, MUBUF, SMEM, SOP1, SOP2, SOPC, SOPP, VOP1, VOP2, VOP3, VOP3P, VOPC};
use crate::read::stages::{Record, signature::Signature};
use crate::read::{Refused, clean};
use crate::write::hlsl::{Names, print};

mod again;
mod arrays;
mod far;
mod fields;
mod long;
mod memory;
mod masks;
mod quads;
mod tables;
mod waves;

const NULL: u32 = 125;
const EXEC: u32 = 126;
/// The first vector register as an operand.
const V: u32 = 256;

fn op(table: &[(u16, &str)], name: &str) -> u32 {
    let found = table.iter().find(|e| e.1 == name);
    u32::from(found.unwrap_or_else(|| panic!("no {name}")).0)
}

fn s1(name: &str, d: u32, a: u32) -> Vec<u32> {
    vec![0xBE80_0000 | d << 16 | op(SOP1, name) << 8 | a]
}

fn s2(name: &str, d: u32, a: u32, b: u32) -> Vec<u32> {
    vec![0x8000_0000 | op(SOP2, name) << 23 | d << 16 | b << 8 | a]
}

fn compare(name: &str, a: u32, b: u32) -> Vec<u32> {
    vec![0xBF00_0000 | op(SOPC, name) << 16 | b << 8 | a]
}

fn jump(name: &str, by: i16) -> Vec<u32> {
    vec![0xBF80_0000 | op(SOPP, name) << 16 | u32::from(by as u16)]
}

fn v1(name: &str, d: u32, a: u32) -> Vec<u32> {
    vec![0x7E00_0000 | d << 17 | op(VOP1, name) << 9 | a]
}

fn v2(name: &str, d: u32, a: u32, b: u32) -> Vec<u32> {
    vec![op(VOP2, name) << 25 | d << 17 | b << 9 | a]
}

fn v3(name: &str, d: u32, a: u32, b: u32, c: u32, literal: Option<u32>) -> Vec<u32> {
    let two = vec![0xD400_0000 | op(VOP3, name) << 16 | d, a | b << 9 | c << 18];
    two.into_iter().chain(literal).collect()
}

/// A line on both halves. `low`, `high`: from which half of each operand the
/// one and the other come.
fn paired(name: &str, d: u32, a: u32, b: u32, low: u32, high: u32) -> Vec<u32> {
    vec![0xCC00_0000 | op(VOP3P, name) << 16 | low << 11 | d, a | b << 9 | high << 27]
}

/// `v_cmpx`: it switches lanes off.
fn only(name: &str, a: u32, b: u32) -> Vec<u32> {
    vec![0x7C00_0000 | op(VOPC, name) << 17 | b << 9 | a]
}

fn load(name: &str, d: u32, base: u32, at: u32, more: u32) -> Vec<u32> {
    vec![0xF400_0000 | op(SMEM, name) << 18 | d << 6 | base >> 1, more << 25 | at]
}

const IDXEN: u32 = 1 << 13;
const OFFEN: u32 = 1 << 12;

fn buffer(name: &str, data: u32, at: u32, base: u32, how: u32) -> Vec<u32> {
    vec![0xE000_0000 | op(MUBUF, name) << 18 | how, 0x8000_0000 | base >> 2 << 16 | data << 8 | at]
}

fn table(user_data: u8, root: Root) -> Param {
    Param { root, words: 1, register: 0, user_data, slot: user_data }
}

/// s0 is the heap, s2 a table of descriptors, s4 the group's column, v0 the
/// thread's.
fn native(lines: &[Vec<u32>], used: Vec<Used>) -> Native {
    let start = [s1("s_mov_b32", 1, 128), s1("s_mov_b32", 3, 128)];
    let end = jump("s_endpgm", 0);
    let words = start.iter().chain(lines).flatten().chain(&end);
    Native {
        code: words.flat_map(|w| w.to_le_bytes()).collect(),
        wave64: false,
        vgprs: 16,
        threads: [32, 1, 1],
        rsrc2: 4 << 1 | 1 << 7,
        params: vec![table(0, Root::ResourceHeap), table(2, Root::Table)],
        used,
        stage: Record::Compute,
        signature: Signature::default(),
        places: vec![],
    }
}

fn buffer_at(dword: u32, kind: Kind, stride: u32) -> Used {
    let register = dword / 8;
    Used { kind, root: Root::Table, table_dword: dword, register, stride, user_data: 2, slot: 2 }
}

fn read(lines: &[Vec<u32>], used: Vec<Used>) -> Result<String, Refused> {
    let p = clean(&native(lines, used))?;
    crate::clean::check::check(&p).unwrap();
    Ok(print(&p, &Names::default()).unwrap())
}

#[track_caller]
fn has(text: &str, lines: &[&str]) {
    for l in lines {
        assert!(text.contains(l), "no `{l}` in\n{text}");
    }
}

/// The descriptor of what a program writes, in s[16:19], and the write of v2.
fn writes(rest: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let own = load("s_load_dwordx4", 16, 2, 0, NULL);
    let store = buffer("buffer_store_dword", 2, 0, 16, OFFEN);
    [own].into_iter().chain(rest.iter().cloned()).chain([store]).collect()
}

fn out() -> Used {
    buffer_at(0, Kind::Uav, 0)
}

/// The loop the console compiler makes of an index that differs per lane.
fn turns(inside: &[Vec<u32>]) -> Vec<Vec<u32>> {
    let head = [
        s1("s_mov_b32", 20, EXEC),
        s1("s_mov_b32", 21, EXEC),
        v1("v_readfirstlane_b32", 4, V + 1),
        only("v_cmpx_eq_u32", 4, 1),
    ];
    let size = inside.iter().flatten().count() as i16;
    let end = [s1("s_andn2_wrexec_b32", 21, 21), jump("s_cbranch_execnz", -(size + 4)), s1("s_mov_b32", EXEC, 20)];
    head.into_iter().chain(inside.iter().cloned()).chain(end).collect()
}

#[test]
fn a_loop_over_the_lanes_is_an_index_per_lane() {
    let inside = [load("s_load_dwordx4", 8, 0, 0, 4), buffer("buffer_load_dword", 2, 0, 8, OFFEN)];
    let lines = [vec![v2("v_lshlrev_b32", 1, 128 + 5, 0)], turns(&inside)].concat();
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["ResourceDescriptorHeap[NonUniformResourceIndex("]);
    assert!(!text.contains("for (;;)"), "{text}");
}

/// Behind such a loop the condition bit is 0, for no lane was left, whatever
/// was compared in front of it.
#[test]
fn the_condition_bit_behind_a_loop_over_the_lanes_is_off() {
    let inside = [load("s_load_dwordx4", 8, 0, 0, 4), buffer("buffer_load_dword", 2, 0, 8, OFFEN)];
    let is_off = |lines: &[Vec<u32>]| {
        let ends = [s2("s_cselect_b32", 22, 255, 128), vec![0x4321], v2("v_add_nc_u32", 2, 22, 2)];
        let lines = [vec![v2("v_lshlrev_b32", 1, 128 + 5, 0)], lines.to_vec(), ends.to_vec()].concat();
        read(&writes(&lines), vec![out()]).unwrap().contains("(false ? 17185 : 0)")
    };
    let same = vec![0xBF06_8080]; // s_cmp_eq_u32 0, 0
    assert!(is_off(&[vec![same.clone()], turns(&inside)].concat()));
    assert!(!is_off(&[turns(&inside), vec![same]].concat()));
}

/// A descriptor of four words in registers per lane: a turn for each other one.
#[test]
fn a_descriptor_that_registers_keep_per_lane_is_the_one_loaded() {
    let same = |d: u32, a: u32, b: u32| vec![0xD400_0000 | op(VOPC, "v_cmp_eq_u64") << 16 | d, a | b << 9];
    let kept = |k: u32| v1("v_mov_b32", 5 + k, 8 + k);
    let pick = |k: u32| v1("v_readfirstlane_b32", 24 + k, V + 5 + k);
    let text = |first: u32, other: u32| {
        let turn = [
            (0..4).map(pick).collect(),
            vec![
                same(22, 24, V + 5),
                same(23, 26, V + first),
                s2("s_and_b32", 22, 22, other),
                s1("s_and_saveexec_b32", 23, 22),
                buffer("buffer_load_dword", 2, 0, 24, OFFEN),
                s2("s_xor_b32", EXEC, EXEC, 23),
            ],
        ]
        .concat();
        let size = turn.iter().flatten().count() as i16;
        let lines = [
            vec![load("s_load_dwordx4", 8, 2, 32, NULL)],
            (0..4).map(kept).collect(),
            vec![s1("s_mov_b32", 20, EXEC)],
            turn,
            vec![jump("s_cbranch_execnz", -(size + 1)), s1("s_mov_b32", EXEC, 20)],
        ];
        read(&writes(&lines.concat()), vec![out(), buffer_at(8, Kind::Srv, 0)])
    };
    let right = text(7, 23).unwrap();
    has(&right, &["t0.Load(thread.x)"]);
    assert!(!right.contains("for (;;)"), "{right}");
    // Two of the words are held against others: not that loop.
    assert!(text(5, 23).is_err());
    // All are compared, and two of the answers are not asked for.
    assert!(text(7, 22).is_err());
}

#[test]
fn a_loop_that_does_more_with_the_lanes_stays() {
    let inside = [
        load("s_load_dwordx4", 8, 0, 0, 4),
        only("v_cmpx_gt_u32", 128 + 9, 0),
        buffer("buffer_load_dword", 2, 0, 8, OFFEN),
    ];
    let lines = [vec![v2("v_lshlrev_b32", 1, 128 + 5, 0)], turns(&inside)].concat();
    let text = read(&writes(&lines), vec![out()]);
    assert!(!text.is_ok_and(|t| t.contains("NonUniformResourceIndex")));
}

#[test]
fn a_store_that_two_arms_share_goes_back_to_each() {
    let store = buffer("buffer_store_dword", 2, 0, 16, OFFEN);
    let lines = [
        v1("v_mov_b32", 2, V),
        compare("s_cmp_eq_u32", 4, 128),
        jump("s_cbranch_scc1", 3),
        load("s_load_dwordx4", 16, 2, 0, NULL),
        jump("s_branch", 2),
        load("s_load_dwordx4", 16, 2, 32, NULL),
        store,
    ];
    let text = read(&lines, vec![out(), buffer_at(8, Kind::Uav, 0)]).unwrap();
    has(&text, &["u0.Store(", "u1.Store("]);
}

/// `if (any(id < 9)) t = u1; t.Store()`: the arm loads the descriptor for the
/// whole wave, also for its lanes that go round the arm. Which of the two they
/// store to is asked of the wave, not of the lane.
#[test]
fn a_store_behind_an_arm_of_some_lanes_goes_where_the_wave_does() {
    let first = buffer("buffer_store_dword", 0, 0, 16, OFFEN);
    let lines = [
        load("s_load_dwordx4", 16, 2, 0, NULL),
        v1("v_mov_b32", 2, V),
        s1("s_mov_b32", 20, EXEC),
        only("v_cmpx_gt_u32", 128 + 9, 0),
        jump("s_cbranch_execz", 4),
        first,
        load("s_load_dwordx4", 16, 2, 32, NULL),
        s1("s_mov_b32", EXEC, 20),
        buffer("buffer_store_dword", 2, 0, 16, OFFEN),
    ];
    let text = read(&lines, vec![out(), buffer_at(8, Kind::Uav, 0)]).unwrap();
    has(&text, &["bool v0 = thread.x < 9;", "bool v1 = WaveActiveAnyTrue(v0);", "if (v1)"]);
    let [arm, one, two] = ["if (v0)", "u1.Store(", "else"].map(|l| text.find(l).unwrap());
    assert!(arm < one && one < two && text.matches("u0.Store(").count() == 2, "{text}");
}

/// Each arm works out the offset for itself and does something else with the
/// buffer; a line further on reads the one there is.
#[test]
fn a_descriptor_that_both_arms_load_alike_is_one() {
    let text = |other: u32| {
        let arm = |by: u32, d: u32| {
            let at = s2("s_lshl_b32", 5, 4, 128 + by);
            [at, load("s_load_dwordx4", 16, 0, 0, 5), buffer("buffer_load_dword", 2, d, 16, OFFEN)]
        };
        let (one, two) = (arm(5, 0).concat(), arm(other, 1).concat());
        let lines = [
            v2("v_lshlrev_b32", 1, 128 + 3, V),
            compare("s_cmp_eq_u32", 4, 128 + 9),
            jump("s_cbranch_scc1", one.len() as i16 + 1),
            one,
            jump("s_branch", two.len() as i16),
            two,
            compare("s_cmp_eq_u32", 4, 128 + 7),
            jump("s_cbranch_scc1", 2),
            buffer("buffer_atomic_add", 2, 0, 16, OFFEN),
        ];
        read(&lines, vec![])
    };
    let same = text(5).unwrap();
    assert_eq!(same.matches("InterlockedAdd(").count(), 1, "{same}");
    assert!(text(6).is_err_and(|e| format!("{e:?}").contains("a descriptor chosen while the program runs")));
}

#[test]
fn the_elements_of_a_buffer_are_its_size_by_its_stride() {
    for stride in [16, 24] {
        let lines = [load("s_load_dwordx4", 8, 2, 32, NULL), v1("v_mov_b32", 2, 10)];
        let text = read(&writes(&lines), vec![out(), buffer_at(8, Kind::Srv, stride)]).unwrap();
        has(&text, &["t0.GetDimensions(v0_0, v0_1);", "thread.x, v0_0)"]);
        assert!(!text.contains(">>") && !text.contains(" / "), "{text}");
    }
}

/// A texture that only gives its size: its height less one is a field of word 2.
#[test]
fn a_texture_nobody_reads_gives_its_height_and_no_depth() {
    let field = |word: u32, bits: u32| {
        let part = [s2("s_bfe_u32", 20, 8 + word, 255), vec![bits]].concat();
        let lines = [load("s_load_dwordx8", 8, 0, 64, NULL), part, v1("v_mov_b32", 2, 20)];
        read(&writes(&lines), vec![out()])
    };
    has(&field(2, 0x0010_000E).unwrap(), &["Texture2D<float>", "ResourceDescriptorHeap[2]", ".GetDimensions("]);
    assert_eq!(field(4, 0x000D_0000).unwrap_err().name(), "a descriptor or an address read as a number");
}

/// The width less one is in words 1 and 2, and each asks anew for the index,
/// which is made from an offset that is no plain product of a descriptor.
#[test]
fn a_width_is_of_one_texture_where_its_offset_is_masked() {
    let offset = |d: u32, by: u32| {
        let mask = [s2("s_and_b32", d, d, 255), vec![0x1FFF_FFE0]].concat();
        [s2("s_lshr_b32", d, 4, 128 + by), mask].concat()
    };
    let text = |other: u32| {
        let width = [s2("s_and_b32", 20, 20, 255), vec![0xFFFF]].concat();
        let lines = [
            offset(5, 3),
            offset(6, other),
            load("s_load_dwordx8", 8, 0, 0, 5),
            load("s_load_dwordx8", 24, 0, 0, 6),
            s2("s_lshl_b32", 20, 24 + 2, 128 + 2),
            s2("s_lshr_b32", 21, 8 + 1, 128 + 30),
            s2("s_or_b32", 20, 21, 20),
            width,
            v1("v_mov_b32", 2, 20),
        ];
        read(&writes(&lines), vec![out()])
    };
    has(&text(3).unwrap(), &["ResourceDescriptorHeap[(group.x >> 3 & 0x1fffffe0) >> 5]", "uint v0 = v0_0;", "thread.x, v0 - 1)"]);
    // Words of two textures make no width.
    assert_eq!(text(4).unwrap_err().name(), "a descriptor or an address read as a number");
}

#[test]
fn a_heap_buffer_read_by_element_has_a_stride_of_its_slot() {
    let lines = [load("s_load_dwordx4", 8, 0, 64, NULL), buffer("buffer_load_dword", 2, 0, 8, IDXEN | 12)];
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["// An element is 16 bytes or longer: the program does not say.", "ResourceDescriptorHeap[2]", "[thread.x].f_3"]);
}

#[test]
fn a_row_of_constants_is_sixteen_bytes() {
    let lines = [load("s_load_dwordx4", 8, 2, 32, NULL), buffer("buffer_load_dword", 2, 0, 8, IDXEN | 4)];
    let text = read(&writes(&lines), vec![out(), buffer_at(8, Kind::Cbv, 0)]).unwrap();
    has(&text, &["b0[thread.x].y"]);
}

/// The expression a program of one value stores.
fn stored(lines: &[Vec<u32>]) -> String {
    let text = read(&writes(lines), vec![out()]).unwrap();
    text.lines().filter(|l| l.contains('=') || l.contains("Store")).map(str::trim).collect::<Vec<_>>().join("\n")
}

#[test]
fn bytes_picked_from_two_words() {
    // Bytes 0 and 1 of one word above those of the other.
    let halves = stored(&[v3("v_perm_b32", 2, V, 4, 255, Some(0x0504_0100))]);
    let one = stored(&[v3("v_perm_b32", 2, V, V, 255, Some(0x0C0C_0C01))]);
    let swapped = stored(&[v3("v_perm_b32", 2, V, 128, 255, Some(0x0405_0607))]);
    has(&halves, &["(uint)(uint16_t)group.x | (uint)(uint16_t)thread.x << 16)"]);
    has(&one, &["thread.x, thread.x >> 8 & 255)"]);
    has(&swapped, &["thread.x << 24 | (thread.x << 8 & 0xff0000 | (thread.x >> 8 & 65280 | thread.x >> 24))"]);
}

#[test]
fn a_float_put_into_a_byte() {
    let lines = [
        v1("v_cvt_f32_u32", 1, V),
        v3("v_cvt_pk_u8_f32", 3, V + 1, 128, 128, None),
        v3("v_cvt_pk_u8_f32", 4, V + 1, 129, V + 3, None),
        v3("v_cvt_pk_u8_f32", 2, V + 1, 130, V + 4, None),
    ];
    let text = stored(&lines);
    let one = "min((uint)round(v0), 255)";
    // No mask on what stands below.
    has(&text, &[&format!("{one} << 16 | ({one} << 8 | {one})")]);
}

#[test]
fn integers_of_16_bits() {
    // The upper half of the register is what it was, so it is cut off here.
    let own = |name, a, b| {
        let line = v3(name, 3, a, b, 0, None);
        stored(&[line, v2("v_and_b32", 2, 255, 3).into_iter().chain([0xFFFF]).collect()])
    };
    // The count of a shift stands first in the line.
    has(&own("v_lshrrev_b16", 128 + 3, V), &["(uint16_t)thread.x >> (uint16_t)3"]);
    has(&own("v_lshlrev_b16", 128 + 3, V), &["(uint16_t)thread.x << (uint16_t)3"]);
    has(&own("v_ashrrev_i16", 128 + 3, V), &["(int16_t)", ">> (uint16_t)3"]);
    has(&own("v_mul_lo_u16", V, 4), &["(uint16_t)group.x * (uint16_t)thread.x"]);
    has(&own("v_sub_nc_u16", 4, V), &["(uint16_t)group.x - (uint16_t)thread.x"]);
}

#[test]
fn a_float_on_an_integer_of_16_bits_is_refused() {
    let line = v3("v_add_nc_u16", 2, V, 242, 0, None);
    assert!(read(&writes(&[line]), vec![out()]).is_err());
}

#[test]
fn paired_integers_take_the_half_the_line_names() {
    // The low half shifts the high one and the other way round, by the low
    // half of the constant both times.
    let text = stored(&[paired("v_pk_lshrrev_b16", 2, 128 + 8, V, 2, 0)]);
    has(&text, &["(uint)((uint16_t)(thread.x >> 16) >> (uint16_t)8) | (uint)((uint16_t)thread.x >> (uint16_t)8) << 16"]);
}

/// What a program stores of the first four constants, in s[12:15].
fn of_constants(lines: &[Vec<u32>]) -> String {
    let start = [load("s_load_dwordx4", 8, 2, 32, NULL), load("s_buffer_load_dwordx4", 12, 8, 0, NULL)];
    let lines = [&start[..], lines].concat();
    read(&writes(&lines), vec![out(), buffer_at(8, Kind::Cbv, 0)]).unwrap()
}

#[test]
fn as_many_low_bits_as_a_number_says() {
    let text = of_constants(&[
        s2("s_and_b32", 13, 13, 128 + 31),
        s2("s_lshl_b32", 13, 13, 128 + 16),
        s2("s_bfe_u32", 12, 12, 13),
        v1("v_mov_b32", 2, 12),
    ]);
    has(&text, &["(1u << (b0_0.y & 31)) - 1 & b0_0.x"]);
    // A width that may be more than the word has: all of it then.
    let text = of_constants(&[
        s2("s_lshl_b32", 13, 13, 128 + 16),
        s2("s_bfe_u32", 12, 12, 13),
        v1("v_mov_b32", 2, 12),
    ]);
    has(&text, &["v3 < 32 ? (1u << v3) - 1 & v4 : v4"]);
}

/// `x >> at & (1u << n) - 1`, the width a number of the program.
#[test]
fn a_bit_field_as_wide_as_a_number_says() {
    let field = |at: u32| v3("v_bfe_u32", 2, V, at, 4, None);
    has(&stored(&[field(4)]), &["(thread.x >> group.x) & ((1u << group.x) - 1)"]);
    has(&stored(&[field(128)]), &["thread.x & ((1u << group.x) - 1)"]);
    has(&stored(&[field(128 + 5)]), &["(thread.x >> 5) & ((1u << group.x) - 1)"]);
}

/// The smaller of two signed numbers: the place is declared signed.
#[test]
fn a_signed_atomic_asks_for_a_signed_place() {
    let lines = [load("s_load_dwordx4", 8, 2, 32, NULL), buffer("buffer_atomic_smin", 0, 0, 8, IDXEN | 4)];
    let text = read(&writes(&lines), vec![out(), buffer_at(8, Kind::Uav, 8)]).unwrap();
    has(&text, &["    int f_1;", "InterlockedMin(", "].f_1, (int)thread.x);"]);
}

#[test]
fn integers_of_64_bits_that_are_the_same() {
    let pick = s2("s_cselect_b32", 12, 128 + 5, 128 + 6);
    for (name, asks) in [
        ("s_cmp_eq_u64", ["b0_0.x == b0_0.z", "&&", "b0_0.y == b0_0.w"]),
        ("s_cmp_lg_u64", ["b0_0.x != b0_0.z", "||", "b0_0.y != b0_0.w"]),
    ] {
        has(&of_constants(&[compare(name, 12, 14), pick.clone(), v1("v_mov_b32", 2, 12)]), &asks);
    }
    let zero = only("v_cmpx_eq_u64", 128, 1);
    let lines = [v1("v_mov_b32", 1, V), v1("v_mov_b32", 2, 4), zero];
    has(&read(&writes(&lines), vec![out()]).unwrap(), &["thread.x == 0"]);
}

#[test]
fn one_bit_of_a_word() {
    let text = of_constants(&[s1("s_bitset0_b32", 12, 128 + 31), s1("s_bitset1_b32", 12, 128 + 3), v1("v_mov_b32", 2, 12)]);
    has(&text, &["b0_0 & 0x7fffffff | 8"]);
}

/// The compiler counts the lanes that said yes and asks whether there are any.
#[test]
fn counted_lanes_answer_whether_there_are_any() {
    const VCC: u32 = 106;
    let ask = vec![0x7C00_0000 | op(VOPC, "v_cmp_gt_u32") << 17 | (128 + 9)];
    let lines =
        [ask, s1("s_bcnt1_i32_b32", 5, VCC), s2("s_cselect_b32", 5, 128 + 1, 128), v1("v_mov_b32", 2, 5)];
    has(&read(&writes(&lines), vec![out()]).unwrap(), &["WaveActiveAnyTrue("]);
}

/// A register that has what is no number, a descriptor or half of a mask of
/// lanes, until one arm puts a number there. That side is left out where nobody
/// asks for it, and only there.
#[test]
fn what_is_no_number_stays_in_a_register_unread() {
    let buffers = vec![out(), buffer_at(8, Kind::Cbv, 0), buffer_at(12, Kind::Cbv, 0)];
    let first = || compare("s_cmp_eq_u32", 4, 128);
    let after = |held: Vec<u32>, arm: Vec<u32>, rest: Vec<u32>| {
        let skip = jump("s_cbranch_scc1", arm.len() as i16);
        let lines = [load("s_load_dwordx4", 12, 2, 32, NULL), held, first(), skip, arm, rest].concat();
        read(&writes(&[lines]), buffers.clone())
    };
    let descriptor = |at: u32| load("s_load_dwordx4", 8, 2, at, NULL);
    // The third word of a buffer's descriptor says its size.
    for at in [8, 10] {
        let number = || load("s_buffer_load_dword", at, 12, 0, NULL);
        let (none, taken) = (v1("v_mov_b32", 2, 128), v1("v_mov_b32", 2, at));
        let asked = |c: Vec<u32>| [none.clone(), c, jump("s_cbranch_scc1", taken.len() as i16), taken.clone()].concat();
        let refused = |text: Result<String, Refused>| {
            let why = text.unwrap_err().to_string();
            let both = ["read as a number", "read before it is written"];
            assert!(both.iter().any(|b| why.contains(b)), "{why}");
        };
        for (held, mask) in [(descriptor(48), false), (s1("s_mov_b32", at, EXEC), true)] {
            // Read under the same question.
            has(&after(held.clone(), number(), asked(first())).unwrap(), &["b0_0"]);
            // Read on every way, under another question, and where the answer
            // itself hangs on it, though the other side says a constant.
            refused(after(held.clone(), number(), taken.clone()));
            refused(after(held.clone(), number(), asked(compare("s_cmp_eq_u32", 4, 129))));
            let own = after(held, s1("s_mov_b32", at, 128), asked(compare("s_cmp_eq_u32", at, 128)));
            // Which lanes run is a number where the other side is a constant.
            if mask { has(&own.unwrap(), &["WaveActiveBallot(true).x"]) } else { refused(own) }
        }
        // No side is a number.
        refused(after(descriptor(48), descriptor(32), asked(first())));
    }
}

/// A register that is loaded with one constant again and again is no variable.
#[test]
fn the_same_constant_from_every_way_is_the_constant() {
    let text = |again: u32| {
        let arm = s1("s_mov_b32", 8, again);
        stored(&[s1("s_mov_b32", 8, 128 + 5), compare("s_cmp_eq_u32", 4, 128), jump("s_cbranch_scc0", 1), arm, v1("v_mov_b32", 2, 8)])
    };
    has(&text(128 + 5), &[", 5);"]);
    assert!(text(128 + 6).contains("6"));
}

#[test]
fn two_registers_that_change_places() {
    let lines = [v1("v_mov_b32", 2, 4), v1("v_mov_b32", 3, V), v1("v_swap_b32", 2, V + 3), v2("v_sub_nc_u32", 2, V + 2, 3)];
    has(&stored(&lines), &["thread.x - group.x"]);
}

/// `WaveReadLaneAt(x, i)`, where the line has four times the lane's number.
#[test]
fn a_value_of_the_lane_that_a_number_names() {
    let from = |more: u32| vec![0xD800_0000 | op(DS, "ds_bpermute_b32") << 18 | more, 2 << 24 | 3];
    let four = v2("v_lshlrev_b32", 3, 128 + 2, 0);
    has(&stored(&[four.clone(), from(0)]), &["WaveReadLaneAt(thread.x, thread.x & 31)"]);
    has(&stored(&[four, from(8)]), &["WaveReadLaneAt(thread.x, (thread.x << 2) + 8 >> 2 & 31)"]);
}
