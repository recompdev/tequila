//! Textures, and the fields of the elements of a buffer.

use super::*;
use crate::read::gfx10::opcodes::{MIMG, SOP2};

const TEXELS: u32 = 1 << 12;

/// One component of a 2D image: `at` and what follows it are the coordinates.
fn image(name: &str, data: u32, at: u32, base: u32, sampler: u32, how: u32) -> Vec<u32> {
    let first = 0xF000_0000 | op(MIMG, name) << 18 | 1 << 8 | 1 << 3 | how;
    vec![first, sampler >> 2 << 21 | base >> 2 << 16 | data << 8 | at]
}

#[test]
fn coordinates_in_texels_say_nothing_of_the_texels() {
    let place = [v1("v_mov_b32", 1, 130), load("s_load_dwordx8", 8, 2, 32, NULL)];
    let own = |line: Vec<u32>| writes(&[place.to_vec(), vec![line, v2("v_add_f32", 2, 242, 2)]].concat());
    let used = || vec![out(), buffer_at(8, Kind::Srv, 0)];
    let text = read(&own(image("image_load", 2, 0, 8, 0, TEXELS)), used()).unwrap();
    has(&text, &["Texture2D<float> t0", "t0[uint2(thread.x, 2)]"]);
    let why = read(&own(image("image_sample_lz", 2, 0, 8, 0, TEXELS)), used()).unwrap_err();
    assert!(why.to_string().contains("a sample whose coordinates count texels"), "{why}");
}

/// An arm that runs out of scalar registers moves a descriptor aside and back:
/// the read behind the arms is one. One that brings another descriptor has a
/// read of its own.
#[test]
fn a_descriptor_moved_aside_and_back_is_the_same() {
    let moved = |to: u32, from: u32| (0..4).map(move |k| s1("s_mov_b64", to + 2 * k, from + 2 * k));
    let reads = |arm: Vec<Vec<u32>>| {
        let arm = [vec![v1("v_mov_b32", 1, 131)], arm].concat();
        let start = [
            v1("v_mov_b32", 1, 130),
            load("s_load_dwordx8", 8, 2, 32, NULL),
            load("s_load_dwordx8", 24, 2, 64, NULL),
            compare("s_cmp_eq_u32", 4, 128),
            jump("s_cbranch_scc0", arm.iter().flatten().count() as i16),
        ];
        let lines = [start.to_vec(), arm, vec![image("image_load", 2, 0, 8, 0, TEXELS)]].concat();
        let text = read(&writes(&lines), vec![out(), buffer_at(8, Kind::Srv, 0), buffer_at(16, Kind::Srv, 0)]).unwrap();
        [text.matches("t0[").count(), text.matches("t1[").count()]
    };
    let used_meanwhile = [s1("s_mov_b64", 8, 128), s1("s_mov_b64", 14, 128)];
    assert_eq!(reads(moved(40, 8).chain(used_meanwhile).chain(moved(8, 40)).collect()), [1, 0]);
    assert_eq!(reads(moved(8, 24).collect()), [1, 1]);
    // Aside, and another one back.
    assert_eq!(reads(moved(40, 8).chain(moved(8, 24)).collect()), [1, 1]);
}

/// `t.CalculateLevelOfDetail(s, uv)` of an array: nothing is asked of the
/// register where a sample has its slice.
#[test]
fn a_level_does_not_hang_on_the_slice() {
    const ARRAY: u32 = 4 << 3;
    let lines = [
        v1("v_mov_b32", 1, 130),
        v1("v_mov_b32", 2, 6),
        load("s_load_dwordx8", 8, 2, 32, NULL),
        load("s_load_dwordx4", 20, 2, 64, NULL),
        image("image_get_lod", 2, 0, 8, 20, ARRAY),
    ];
    let used = vec![out(), buffer_at(8, Kind::Srv, 0), buffer_at(16, Kind::Sampler, 0)];
    let text = read(&writes(&lines), used).unwrap();
    has(&text, &["CalculateLevelOfDetail"]);
}

/// A sample of an array of faces: the direction (v0, 1, 2), its place on a face
/// from `start`, on the slice `times * 3 + face`.
fn faces(start: u32, times: u32) -> Result<String, Refused> {
    let constant = |d: u32, x: u32| -> Vec<u32> { v1("v_mov_b32", d, 255).into_iter().chain([x]).collect() };
    let of = |name: &str, d: u32| v3(name, d, V, V + 1, V + 2, None);
    let lines = [
        constant(1, 1.0f32.to_bits()),
        constant(2, 2.0f32.to_bits()),
        of("v_cubema_f32", 4),
        of("v_cubeid_f32", 5),
        of("v_cubesc_f32", 6),
        of("v_cubetc_f32", 7),
        v1("v_rcp_f32", 4, V + 4),
        constant(8, start),
        constant(12, times),
        constant(13, 3.0f32.to_bits()),
        v3("v_mad_f32", 9, V + 6, V + 4, V + 8, None),
        v3("v_mad_f32", 10, V + 7, V + 4, V + 8, None),
        v3("v_mad_f32", 11, V + 12, V + 13, V + 5, None),
        load("s_load_dwordx8", 8, 2, 32, NULL),
        load("s_load_dwordx4", 20, 2, 64, NULL),
        image("image_sample_lz", 2, 9, 8, 20, 5 << 3),
    ];
    read(&writes(&lines), vec![out(), buffer_at(8, Kind::Srv, 0), buffer_at(16, Kind::Sampler, 0)])
}

/// The console has eight slices from cube to cube and the face from 1 to 2; an
/// author's own array of faces is an array.
#[test]
fn a_cube_of_an_array_has_its_number() {
    let [from_1, eight, six] = [1.5f32, 8.0, 6.0].map(f32::to_bits);
    has(&faces(from_1, eight).unwrap(), &["TextureCubeArray<float> t0", "float4(asfloat(thread.x), 1.0, 2.0, 3.0)"]);
    has(&faces(0.5f32.to_bits(), six).unwrap(), &["Texture2DArray<float> t0"]);
    let why = faces(from_1, six).unwrap_err().to_string();
    assert!(why.contains("a cube of an array whose number is not known"), "{why}");
}

/// Where the coordinates are halves so is the bias, in the low half of a word
/// of its own; a level that is read from shares the word of the slice.
#[test]
fn a_bias_and_a_level_are_halves_as_the_coordinates() {
    const HALVES: u32 = 1 << 30;
    let lines = |dim: u32, line: Vec<u32>, how: u32| {
        let mut line = line;
        line[0] = line[0] & !(7 << 3) | dim << 3;
        line[1] |= how;
        let start = [
            v1("v_mov_b32", 1, 255).into_iter().chain([0x1234_bc00]).collect(),
            v1("v_mov_b32", 2, 255).into_iter().chain([0x0003_3800]).collect(),
            load("s_load_dwordx8", 8, 2, 32, NULL),
            load("s_load_dwordx4", 20, 2, 64, NULL),
        ];
        let used = vec![out(), buffer_at(8, Kind::Srv, 0), buffer_at(16, Kind::Sampler, 0)];
        read(&writes(&[start.to_vec(), vec![line]].concat()), used).unwrap()
    };
    const ARRAY: u32 = 5;
    let text = lines(1, image("image_sample_b", 2, 1, 8, 20, 0), HALVES);
    has(&text, &[".SampleBias(", ", (float)float16_t(-1.0))"]);
    let text = lines(1, image("image_sample_b", 2, 0, 8, 20, 0), 0);
    has(&text, &["asfloat(thread.x)"]);
    let text = lines(ARRAY, image("image_load_mip", 2, 1, 8, 0, TEXELS), HALVES);
    has(&text, &["Load(uint4((uint)(uint16_t)48128, (uint)(uint16_t)4660, (uint)(uint16_t)14336, (uint)(uint16_t)3))"]);
}

/// A line on v2 and what follows it, at (thread, 2), with the channels `mask`;
/// what is in v2 behind it is the program's.
fn atomic(name: &str, mask: u32, old: bool) -> Result<String, Refused> {
    let mut line = image(name, 2, 0, 8, 0, TEXELS);
    line[0] = line[0] & !(15 << 8) | mask << 8 | u32::from(old) << 13;
    let start = [v1("v_mov_b32", 1, 130), v1("v_mov_b32", 2, V), v1("v_mov_b32", 3, 131), v1("v_mov_b32", 4, 132), v1("v_mov_b32", 5, 133)];
    let more = if old { vec![v2("v_xor_b32", 2, V + 2, 3)] } else { vec![] };
    let lines = [start.to_vec(), vec![load("s_load_dwordx8", 8, 2, 32, NULL), line], more].concat();
    read(&writes(&lines), vec![out(), buffer_at(8, Kind::Uav, 0)])
}

/// The mask of an atomic counts its words of data: two are one number of 64
/// bits, or a number and the one to compare with.
#[test]
fn an_atomic_on_two_words_is_on_one_number() {
    has(&atomic("image_atomic_umax", 1, false).unwrap(), &["RWTexture2D<uint> ", "InterlockedMax(", ", thread.x);"]);
    has(&atomic("image_atomic_umax", 3, false).unwrap(), &["RWTexture2D<uint64_t> ", "InterlockedMax(", "(uint64_t)(3) << 32 | (thread.x));"]);
    let old = atomic("image_atomic_umax", 3, true).unwrap();
    has(&old, &["uint64_t ", " << 32 | (thread.x), ", " = uint2((uint)", " >> 32));", "v0.x"]);
    has(&atomic("image_atomic_cmpswap", 3, false).unwrap(), &["RWTexture2D<uint> ", "InterlockedCompareStore(", ", 3, thread.x);"]);
    let both = atomic("image_atomic_cmpswap", 15, true).unwrap();
    has(&both, &["InterlockedCompareExchange(", "(uint64_t)(5) << 32 | (4), (uint64_t)(3) << 32 | (thread.x), "]);
    for (name, mask) in [("image_atomic_umax", 7), ("image_atomic_umax", 2), ("image_atomic_cmpswap", 1)] {
        let why = atomic(name, mask, false).unwrap_err().to_string();
        assert!(why.contains("an image atomic on other channels"), "{why}");
    }
}

fn s2(name: &str, d: u32, a: u32, b: u32) -> Vec<u32> {
    vec![0x8000_0000 | op(SOP2, name) << 23 | d << 16 | b << 8 | a]
}

/// Reads of the buffer in s[8:11], elements of `stride` bytes; what they read
/// is added up. `v1` is the place.
fn elements(stride: u32, place: &[Vec<u32>], reads: &[(&str, u32, u32)]) -> String {
    let mut lines = vec![load("s_load_dwordx4", 8, 2, 32, NULL)];
    lines.extend(place.iter().cloned());
    let mut next = 4;
    for &(name, how, at) in reads {
        lines.push(buffer(name, next, 1, 8, how | at));
        next += if name == FOUR { 4 } else { 1 };
    }
    lines.push(v1("v_mov_b32", 2, 242));
    lines.extend((4..next).map(|r| v2("v_add_f32", 2, V + r, 2)));
    read(&writes(&lines), vec![out(), buffer_at(8, Kind::Srv, stride)]).unwrap()
}

const WORD: &str = "buffer_load_dword";
const FOUR: &str = "buffer_load_dwordx4";

#[test]
fn a_place_that_moves_in_the_one_element_is_a_list() {
    let sixteen = v2("v_lshlrev_b32", 1, 128 + 4, 0);
    // A list of five, and behind it one whose last word alone is read.
    let text = elements(512, &[sixteen], &[(FOUR, OFFEN, 40), (WORD, OFFEN, 132), (WORD, 0, 200)]);
    has(&text, &["uint pad_0[10];", "float4 f_10[5];", "St0_30 f_30[5];", "float f_50;"]);
    has(&text, &["t0[0].f_10[thread.x]", "t0[0].f_30[thread.x].f_3"]);
}

#[test]
fn a_loop_written_out_reads_one_list() {
    let sixteen = v2("v_lshlrev_b32", 1, 128 + 4, 0);
    let text = elements(512, &[sixteen], &[(WORD, OFFEN, 40), (WORD, OFFEN, 56), (WORD, OFFEN, 72)]);
    has(&text, &["St0_10 f_10[29];", "f_10[thread.x].f_0", "f_10[thread.x + 1].f_0", "f_10[thread.x + 2].f_0"]);
}

#[test]
fn a_sum_is_an_element_and_a_place_in_a_list() {
    // group.x * 48 + thread.x * 4 + 60, of elements of 48 bytes.
    let place = [
        v3("v_mul_lo_u32", 3, 4, 128 + 48, 0, None),
        v2("v_lshlrev_b32", 1, 128 + 2, 0),
        v2("v_add_nc_u32", 1, V + 3, 1),
    ];
    let text = elements(48, &place, &[(WORD, OFFEN, 60)]);
    has(&text, &["t0[group.x + 1].f_3[thread.x]"]);
}

#[test]
fn a_word_picked_by_bits_says_which_bits() {
    let text = |lines: &[Vec<u32>]| elements(512, lines, &[(FOUR, OFFEN, 32)]);
    // `x >> 5` with its step of 16, and three bits of it.
    let place = [v2("v_lshrrev_b32", 1, 128 + 1, 0), v2("v_and_b32", 1, 193 + 15, 1)];
    has(&text(&place), &["f_8[thread.x >> 5]"]);
    let mask = [v2("v_and_b32", 1, 255, 1), vec![112]].concat();
    has(&text(&[v2("v_lshrrev_b32", 1, 128 + 1, 0), mask]), &["f_8[thread.x >> 5 & 7]"]);
}

#[test]
fn a_word_of_a_small_element_is_held_against_its_end() {
    // One move of `buffer[x / 4][x % 4]`.
    let text = elements(16, &[v2("v_lshlrev_b32", 1, 128 + 2, 0)], &[(WORD, OFFEN, 0)]);
    has(&text, &["t0[thread.x >> 2].f_0[thread.x & 3]"]);
}

#[test]
fn words_that_are_a_row_elsewhere_are_words() {
    let four = v2("v_lshlrev_b32", 1, 128 + 2, 0);
    let text = elements(64, &[four], &[(WORD, OFFEN, 16), (FOUR, OFFEN, 0)]);
    has(&text, &["float f_0[16];", "f_0[thread.x + 4]"]);
    has(&text, &["float4(t0[0].f_0[thread.x], t0[0].f_0[thread.x + 1], t0[0].f_0[thread.x + 2]"]);
}

#[test]
fn a_word_of_a_row_is_picked_in_the_row() {
    let lines = |up: u32| {
        [
            load("s_load_dwordx4", 8, 2, 32, NULL),
            s2("s_lshl_b32", 5, 4, 128 + up),
            load("s_buffer_load_dword", 6, 8, 20, 5),
            v1("v_mov_b32", 2, 6),
        ]
    };
    let text = |up| read(&writes(&lines(up)), vec![out(), buffer_at(8, Kind::Cbv, 0)]).unwrap();
    has(&text(4), &["b0[group.x + 1].y"]);
    has(&text(2), &["b0[(group.x + 5) / 4][(group.x + 5) % 4]"]);
}

#[test]
fn a_place_of_unknown_step_is_one_of_words() {
    let text = elements(64, &[v1("v_mov_b32", 1, V)], &[(WORD, OFFEN, 8)]);
    has(&text, &["float f_2[14];", "t0[0].f_2[thread.x >> 2]"]);
}

/// A read of the buffer whose place in the heap, in bytes, is s5.
fn from_heap(place: &[Vec<u32>]) -> String {
    let read_it = [load("s_load_dwordx4", 8, 0, 0, 5), buffer("buffer_load_dword", 2, 0, 8, OFFEN)];
    read(&writes(&[place, &read_it].concat()), vec![out()]).unwrap()
}

#[test]
fn a_descriptor_whose_index_is_chosen() {
    let text = from_heap(&[
        compare("s_cmp_eq_u32", 4, 128),
        jump("s_cbranch_scc1", 2),
        s2("s_lshl_b32", 5, 4, 128 + 5),
        jump("s_branch", 1),
        s2("s_lshl_b32", 5, 4, 128 + 6),
    ]);
    has(&text, &["ResourceDescriptorHeap["]);
}

#[test]
fn an_index_of_the_first_lane_is_its_number() {
    let own = [v2("v_lshlrev_b32", 5, 128 + 5, 0), v1("v_readfirstlane_b32", 5, V + 5)];
    has(&from_heap(&own), &["uint v0 = WaveReadLaneFirst(thread.x);", "ResourceDescriptorHeap[v0]"]);
}

/// The number of a descriptor out of memory, in s6: the engine has marks of its
/// own in the top bits, and the console's shift to bytes drops them.
fn marked(place: &[Vec<u32>]) -> String {
    let number = [load("s_load_dwordx4", 12, 2, 32, NULL), load("s_buffer_load_dword", 6, 12, 0, NULL)];
    let read_it = [load("s_load_dwordx4", 8, 0, 32, 5), buffer("buffer_load_dword", 2, 0, 8, OFFEN)];
    read(&writes(&[&number, place, &read_it].concat()), vec![out(), buffer_at(8, Kind::Cbv, 0)]).unwrap()
}

#[test]
fn marks_above_the_number_of_a_descriptor_are_dropped() {
    let heap = |line| marked(&[line]);
    // Shifted, or multiplied; the entry behind it comes after.
    for line in [s2("s_lshl_b32", 5, 6, 128 + 5), s2("s_mul_i32", 5, 6, 128 + 32)] {
        has(&heap(line), &["ResourceDescriptorHeap[(b0_0 & 0x7ffffff) + 1]"]);
    }
    // Pairs of descriptors: one more bit is lost.
    has(&heap(s2("s_lshl_b32", 5, 6, 128 + 6)), &["ResourceDescriptorHeap[((b0_0 & 0x3ffffff) << 1) + 1]"]);
}

#[test]
fn a_sum_keeps_what_its_own_shift_leaves() {
    // The sum first: all of it goes through the shift.
    let first = [s2("s_add_i32", 6, 6, 4), s2("s_lshl_b32", 5, 6, 128 + 5)];
    has(&marked(&first), &["ResourceDescriptorHeap[(group.x + b0_0 & 0x7ffffff) + 1]"]);
    // The shift first: the sum is one of bytes, and what is left of it is shifted back.
    let after = [s2("s_lshl_b32", 5, 6, 128 + 5), s2("s_lshl_b32", 7, 4, 128 + 5), s2("s_add_i32", 5, 5, 7)];
    let text = marked(&after);
    has(&text, &[">> 5) + 1]"]);
    assert!(!text.contains("0x7ffffff"), "{text}");
}

#[test]
fn a_number_without_room_for_marks_has_no_mask() {
    let masked = |keep: &[Vec<u32>]| marked(&[keep, &[s2("s_lshl_b32", 5, 6, 128 + 5)]].concat());
    // The low 16 bits, 27 bits, and one bit more.
    let field = |bits: u32| [s1("s_mov_b32", 7, 255), vec![bits << 16], s2("s_bfe_u32", 6, 6, 7)];
    for (bits, own) in [(16, "65535"), (27, "0x7ffffff")] {
        has(&masked(&field(bits)), &[&format!("ResourceDescriptorHeap[(b0_0 & {own}) + 1]")]);
    }
    has(&masked(&field(28)), &["ResourceDescriptorHeap[(b0_0 & 0xfffffff & 0x7ffffff) + 1]"]);
    // A shift by the author leaves 27 bits as well.
    let text = masked(&[s2("s_lshr_b32", 6, 6, 128 + 5)]);
    has(&text, &["ResourceDescriptorHeap[(b0_0 >> 5) + 1]"]);
}

/// Of the first lane's number and of one per lane it is the same.
#[test]
fn marks_are_dropped_of_a_number_per_lane() {
    let lines = [v1("v_mov_b32", 5, 6), v2("v_add_nc_u32", 5, V + 5, 0), v2("v_lshlrev_b32", 5, 128 + 5, 5), v1("v_readfirstlane_b32", 5, V + 5)];
    has(&marked(&lines), &["WaveReadLaneFirst(", "& 0x7ffffff"]);
}

/// 16 bytes for a sampler: 28 bits of its number are kept.
#[test]
fn marks_above_the_number_of_a_sampler_are_dropped() {
    let lines = [
        v1("v_mov_b32", 1, 130),
        load("s_load_dwordx4", 24, 2, 32, NULL),
        load("s_buffer_load_dword", 6, 24, 0, NULL),
        s2("s_lshl_b32", 6, 6, 128 + 4),
        load("s_load_dwordx8", 8, 2, 64, NULL),
        load("s_load_dwordx4", 20, 2, 0, 6),
        image("image_sample_lz", 2, 0, 8, 20, 0),
    ];
    let sampler = Used { kind: Kind::Sampler, ..buffer_at(0, Kind::Srv, 0) };
    let text = read(&writes(&lines), vec![out(), buffer_at(8, Kind::Cbv, 0), buffer_at(16, Kind::Srv, 0), sampler]).unwrap();
    has(&text, &["[b0_0 & 0xfffffff]"]);
}

#[test]
fn an_index_kept_in_another_register_is_the_same_index() {
    let text = from_heap(&[
        s2("s_lshl_b32", 5, 4, 128 + 5),
        compare("s_cmp_eq_u32", 4, 128),
        jump("s_cbranch_scc1", 3),
        s1("s_mov_b32", 6, 5),
        s1("s_mov_b32", 5, 128),
        s1("s_mov_b32", 5, 6),
    ]);
    has(&text, &["ResourceDescriptorHeap[group.x]"]);
}

/// Outside the `if` the register of the index holds something else.
#[test]
fn an_index_per_lane_is_asked_for_by_the_lanes_that_have_it() {
    let inside = [load("s_load_dwordx4", 8, 0, 0, 4), buffer("buffer_load_dword", 2, 0, 8, OFFEN)];
    let before = vec![
        s1("s_mov_b32", 4, 128 + 7),
        v1("v_mov_b32", 2, 128),
        v2("v_lshlrev_b32", 1, 128 + 5, 0),
        s1("s_mov_b32", 22, EXEC),
        only("v_cmpx_gt_u32", 128 + 9, 0),
    ];
    let lines = [before, turns(&inside), vec![s1("s_mov_b32", EXEC, 22)]].concat();
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["ResourceDescriptorHeap[NonUniformResourceIndex(thread.x)]"]);
}

/// In a turn for the lanes of one place the index is read from memory there.
#[test]
fn an_index_read_at_a_place_per_lane_is_one_per_lane() {
    let inside = [
        load("s_buffer_load_dword", 5, 8, 0, 4),
        s2("s_lshl_b32", 5, 5, 128 + 5),
        load("s_load_dwordx4", 12, 0, 0, 5),
        buffer("buffer_load_dword", 2, 0, 12, OFFEN),
    ];
    let lines = [vec![load("s_load_dwordx4", 8, 2, 32, NULL), v2("v_lshlrev_b32", 1, 128 + 2, 0)], turns(&inside)].concat();
    let text = read(&writes(&lines), vec![out(), buffer_at(8, Kind::Cbv, 0)]).unwrap();
    has(&text, &["ResourceDescriptorHeap[NonUniformResourceIndex("]);
}

#[test]
fn slopes_on_a_face_are_slopes_of_the_direction() {
    const HALF: u32 = 240;
    let (d, x, y) = ([V, 4, 242], [V, 244, 4], [4, V, 242]);
    let of = |name: &str, to: u32, [a, b, c]: [u32; 3]| v3(name, to, a, b, c, None);
    // `m`, `1 / (m * m)`, and the four slopes from v40 on.
    let long = vec![0xD400_0000 | (0x100 + op(VOP2, "v_mul_f32")) << 16 | 1 << 8 | 25, (V + 20) | HALF << 9];
    let lines = |major: [u32; 3], shared: bool| {
        // Where all lanes share the direction, its half length is in s28 and
        // its place on the face in s29 and s30.
        let [m, s, t] = if shared { [28, 29, 30] } else { [V + 25, V + 44, V + 45] };
        let mut lines = vec![
            load("s_load_dwordx8", 8, 2, 32, NULL),
            load("s_load_dwordx4", 24, 2, 96, NULL),
            of("v_cubema_f32", 20, d),
            of("v_cubesc_f32", 44, d),
            of("v_cubetc_f32", 45, d),
            of("v_cubeid_f32", 46, d),
            long.clone(),
            v1("v_readfirstlane_b32", 28, V + 25),
            v1("v_readfirstlane_b32", 29, V + 44),
            v1("v_readfirstlane_b32", 30, V + 45),
            vec![0xD400_0000 | (0x100 + op(VOP2, "v_mul_f32")) << 16 | 26, m | m << 9],
            v1("v_rcp_f32", 26, V + 26),
        ];
        for (k, of_x, own) in [(0, x, major), (2, y, y)] {
            lines.extend([of("v_cubema_f32", 30, own), v2("v_mul_f32", 31, HALF, 30)]);
            for (side, name) in ["v_cubesc_f32", "v_cubetc_f32"].into_iter().enumerate() {
                let side = side as u32;
                let mut less = v3("v_mad_f32", 34, m, V + 32, V + 33, None);
                less[1] |= 1 << 31;
                lines.extend([of(name, 32, of_x), v2("v_mul_f32", 33, [s, t][side as usize], 31), less]);
                lines.extend([v2("v_mul_f32", 34, HALF, 34), v2("v_mul_f32", 40 + k + side, V + 34, 26)]);
            }
        }
        lines.push(image("image_sample_d", 2, 40, 8, 24, 2 << 3));
        let used = vec![out(), buffer_at(8, Kind::Srv, 0), buffer_at(24, Kind::Sampler, 0)];
        read(&writes(&lines), used)
    };
    for shared in [false, true] {
        let text = lines(x, shared).unwrap();
        has(&text, &["TextureCube<float> t0", "t0.SampleGrad(s0, float3(asfloat(thread.x), asfloat(group.x), 1.0), "]);
        has(&text, &["float3(asfloat(thread.x), 2.0, asfloat(group.x)), float3(asfloat(group.x), asfloat(thread.x), 1.0))"]);
    }
    // The longest part of something else.
    assert!(lines(d, false).unwrap_err().to_string().contains("slopes on the face of a cube"));
}

/// `u.Store(x + 4, x)` for an `x` that the rest of the program adds as a float:
/// the place it goes to is a whole number all the same.
#[test]
fn a_value_stored_at_the_place_it_names() {
    let own = load("s_load_dwordx4", 16, 2, 0, NULL);
    let sum = || v2("v_add_f32", 2, V + 3, 2);
    let lines = [
        own,
        buffer("buffer_load_dword", 3, 0, 16, OFFEN),
        v1("v_mov_b32", 2, 242),
        sum(),
        sum(),
        sum(),
        buffer("buffer_store_dword", 3, 3, 16, OFFEN | 4),
    ];
    let text = read(&writes(&lines), vec![out()]).unwrap();
    has(&text, &["float v", "Store(asuint(v"]);
}
