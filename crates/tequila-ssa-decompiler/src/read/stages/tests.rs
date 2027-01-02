//! The lists of a container and the facts of a record, from bytes made here.

use super::record::{mesh, pixel, vertex};
use super::signature::signature;
use super::unread::{Slot, tests::usual};
use super::*;
use crate::clean::{At, Interpolation, Place, Scalar, Semantic, Ty};
use crate::read::Refused;

struct Bytes(Vec<u8>);

impl Bytes {
    fn put(&mut self, at: usize, data: &[u8]) -> &mut Self {
        if self.0.len() < at + data.len() {
            self.0.resize(at + data.len(), 0);
        }
        self.0[at..at + data.len()].copy_from_slice(data);
        self
    }

    fn word(&mut self, at: usize, word: u32) -> &mut Self {
        self.put(at, &word.to_le_bytes())
    }
}

/// An element: name's place, first number's, rows, row, column and width,
/// kind, scalar, interpolation.
type Element = (u32, u32, u8, Option<u8>, [u8; 2], [u8; 3]);

fn facts(names: &[u8], numbers: &[u32], lists: [&[Element]; 3]) -> Vec<u8> {
    let mut out = Bytes(vec![]);
    out.word(0, 36).put(4 + 28, &lists.map(|l| l.len() as u8)).word(40, 0);
    let mut more = |word: &[u8]| {
        let at = out.0.len();
        out.put(at, word);
    };
    more(&(names.len() as u32).to_le_bytes());
    more(names);
    more(&(numbers.len() as u32).to_le_bytes());
    numbers.iter().for_each(|n| more(&n.to_le_bytes()));
    more(&16u32.to_le_bytes());
    for &(name, number, rows, row, [column, width], [kind, scalar, mode]) in lists.into_iter().flatten() {
        more(&name.to_le_bytes());
        more(&number.to_le_bytes());
        let placed = u8::from(row.is_some()) << 6 | column << 4 | width;
        more(&[rows, row.unwrap_or(255), placed, kind, scalar, mode, 0, 0]);
    }
    out.0
}

fn container(parts: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = Bytes(b"DXBC".to_vec());
    out.word(0x1C, parts.len() as u32);
    let mut at = 0x20 + 4 * parts.len();
    for (k, (name, data)) in parts.iter().enumerate() {
        out.word(0x20 + 4 * k, at as u32).put(at, *name).word(at + 4, data.len() as u32).put(at + 8, data);
        at += 8 + data.len();
    }
    out.0
}

const FLOAT: u8 = 3;
const HALF: u8 = 6;

#[test]
fn every_row_of_the_signature_is_a_parameter() {
    let inputs: [Element; 3] = [
        (1, 0, 2, Some(0), [1, 3], [0, FLOAT, 2]),
        (6, 2, 1, Some(2), [0, 4], [3, FLOAT, 4]),
        (6, 2, 1, Some(3), [0, 1], [13, 1, 1]),
    ];
    let outputs: [Element; 2] = [(6, 2, 1, Some(0), [0, 4], [16, HALF, 0]), (6, 2, 1, None, [0, 1], [19, FLOAT, 0])];
    let file = container(&[
        (b"PSV0", facts(b"\0UV_A\0\0\0", &[4, 5, 0], [&inputs, &outputs, &[]])),
        (b"SFI0", 0x4_0000u64.to_le_bytes().to_vec()),
    ]);
    let s = signature(&file).unwrap();
    assert!(s.native_halves);
    let seen: Vec<_> = s.interface.inputs.iter().map(|p| (p.semantic.clone(), p.index, p.ty, p.place)).collect();
    let uv = |index, row| (Semantic::Named("UV_A".into()), index, Ty::of(Scalar::F32, 3), Some(Place { row, column: 1 }));
    assert_eq!(seen[..2], [uv(4, 0), uv(5, 1)]);
    assert_eq!(seen[2].0, Semantic::Position);
    assert_eq!((seen[3].0.clone(), seen[3].2), (Semantic::FrontFace, Ty::BOOL));
    assert_eq!(s.interface.inputs[0].interpolation, Interpolation::Smooth { perspective: true, at: At::Center });
    assert_eq!(s.interface.outputs[0].ty, Ty::of(Scalar::F16, 4));
    assert_eq!((&s.interface.outputs[1].semantic, s.interface.outputs[1].place), (&Semantic::DepthGreaterEqual, None));
    assert_eq!(s.unwritten, [0, 0]);
}

#[test]
fn a_component_that_no_line_writes_is_named() {
    let outputs: [Element; 1] = [(1, 0, 1, Some(3), [1, 2], [0, FLOAT, 2])];
    let mut list = Bytes(vec![]);
    // One entry: its name, its number, its row, and `z` never written.
    list.word(0, 1).word(4, 8).word(8 + 4, 40).word(8 + 8, 7).word(8 + 20, 3).put(8 + 24, &[6, 0b0100]).put(40, b"UV\0");
    let file = container(&[(b"PSV0", facts(b"\0UV\0", &[7], [&[], &outputs, &[]])), (b"OSG1", list.0)]);
    assert_eq!(signature(&file).unwrap().unwritten, [0b10]);
}

#[test]
fn what_the_lists_cannot_be_is_refused() {
    let odd: [Element; 1] = [(1, 0, 1, Some(0), [0, 4], [99, FLOAT, 2])];
    let file = container(&[(b"PSV0", facts(b"\0UV\0", &[0], [&odd, &[], &[]]))]);
    assert_eq!(signature(&file).unwrap_err(), Refused::Container("a system value the reader does not know"));
    assert_eq!(signature(&container(&[])).unwrap_err(), Refused::Container("no pipeline facts in it"));
    let whole = facts(b"\0UV\0", &[0], [&odd, &[], &[]]);
    for cut in (0..whole.len()).step_by(3) {
        assert!(signature(&container(&[(b"PSV0", whole[..cut].to_vec())])).is_err());
    }
}

/// A pixel's record without exports.
fn record() -> Bytes {
    let mut r = Bytes(vec![0; 0x14C + 8 * 404]);
    (0..8).for_each(|k| {
        r.word(0x14C + 404 * k, u32::MAX);
    });
    r
}

#[test]
fn a_pixel_starts_with_what_its_record_says() {
    let mut r = record();
    // The second attribute stands first: it is packed with row 6.
    r.word(0x124, 2).put(0x24, &[6, 5, 15, 1, 0, 6, 0, 0b1_1000]).put(0x2C, &[6, 2, 15, 0, 0, 0, 0, 0b101]);
    r.word(0x134, 1 << 1 | 1 << 8 | 1 << 11 | 1 << 12).word(0x138, 1 << 12);
    let p = pixel(&r.0, &mut []).unwrap();
    let plain = Attribute { row: 2, mask: 15, second: None, half: false, by_vertex: true };
    assert_eq!(p.attributes, [plain, Attribute { row: 5, mask: 15, second: Some(6), half: true, by_vertex: false }]);
    let place = |part| Begins::Place { perspective: true, at: At::Center, part };
    assert_eq!(p.begins, [place(0), place(1), Begins::Position(0), Begins::Position(3), Begins::FrontFace]);
    assert!(p.early_depth && !p.kills);
}

#[test]
fn an_export_gets_its_plain_form() {
    let mut r = record();
    let at = 0x14C + 404;
    r.word(0x148, 2).word(at, 1).word(at + 4 + 9 * 40, 0xAAAA_AAAA).word(at + 8 + 9 * 40, 0xBBBB_BBBB);
    let mut code = vec![0; 16];
    pixel(&r.0, &mut code).unwrap();
    assert_eq!(code, [[0; 4], [0xAA; 4], [0xBB; 4], [0; 4]].concat());
    assert_eq!(pixel(&r.0, &mut [0; 8]).unwrap_err(), Refused::Container("an export outside the code"));
}

#[test]
fn a_vertex_and_a_mesh_say_their_rows() {
    let mut r = Bytes(vec![0; 0x450]);
    r.word(0xC4, 1).put(0x24, &[6, 3, 0b0011, 8, 0]);
    r.word(0x188, 2).put(0xC8, &[6, 1, 0, 0, 0, 3]).put(0xCE, &[7, 4, 1, 0, 0, 0]);
    r.put(0x448, &[128, 0, 64, 0, 126, 0, 0, 2]);
    let mut code = [0xBF80_0000u32, 0xBE84_2104, 0xBE84_2104].map(u32::to_le_bytes).concat();
    let v = vertex(&r.0, &mut code).unwrap();
    assert_eq!(code, [0xBF80_0000u32, 0xBF80_0000, 0xBE84_2104].map(u32::to_le_bytes).concat());
    assert_eq!(vertex(&r.0, &mut code[..4]).unwrap_err(), Refused::Container("vertex rows that nobody fetches"));
    assert_eq!(v.fetched, [Fetched { row: 3, mask: 3, register: 8 }]);
    let half = Exported { row: 1, param: 0, distance: false, half: true, packed: true };
    assert_eq!(v.exported, [half, Exported { row: 4, param: 1, distance: true, half: false, packed: false }]);
    let m = mesh(&r.0, 512).unwrap();
    assert_eq!((m.threads, m.vertices, m.primitives, m.topology, m.group_bytes), (128, 64, 126, 2, 512));
    assert_eq!(m.exported, v.exported);
}

/// A whole container of a pixel program with one input row and one target.
fn program(code: &[u32], input: Element, attribute: [u8; 8], filled: u32) -> Vec<u8> {
    let mut r = record();
    r.word(0x124, 1).put(0x24, &attribute).word(0x134, filled);
    whole(code, &r, &[input], &[(5, 0, 1, Some(0), [0, 2], [16, FLOAT, 0])])
}

/// A container around a code, its record and its rows.
fn whole(code: &[u32], r: &Bytes, inputs: &[Element], outputs: &[Element]) -> Vec<u8> {
    of_stage(0x30, code, r, inputs, outputs)
}

/// `slot`: where the native form names the stage's record.
fn of_stage(slot: usize, code: &[u32], r: &Bytes, inputs: &[Element], outputs: &[Element]) -> Vec<u8> {
    const START: usize = 0x68;
    let known = match slot {
        0x30 => Slot::Pixel,
        0x28 => Slot::Vertex,
        _ => Slot::BeforeGeometry,
    };
    let (mut common, mut stage) = (vec![0; 0x54], r.0.clone());
    usual(known, &mut common, &mut stage);
    let mut native = Bytes(vec![0; 0x10]);
    native.put(0, b"FSSM").word(4, 0x101);
    (0..0x68).step_by(8).for_each(|other| {
        native.put(0x10 + other, &0xDEAD_BEEF_DEAD_BEEFu64.to_le_bytes());
    });
    native.word(0x10 + slot, START as u32).word(0x14 + slot, 0);
    let at = START + 0x54 + stage.len();
    native.put(0x10 + START, &common);
    native.word(0x10 + START, at as u32).word(0x10 + START + 8, 4 * code.len() as u32);
    native.put(0x10 + START + 0x54, &stage);
    code.iter().enumerate().for_each(|(k, w)| {
        native.word(0x10 + at + 4 * k, *w);
    });
    let mut part = Bytes(vec![]);
    part.put(0x18, b"XDAT").word(0x1C, 1).word(0x24, 0x0C).word(0x28, 0x30).word(0x2C, native.0.len() as u32).put(0x30, &native.0);
    container(&[(b"DXIL", part.0), (b"PSV0", facts(b"\0UV\0\0\0\0\0", &[0, 1], [inputs, outputs, &[]]))])
}

fn interpolate(step: u32, to: u32, chan: u32, from: u32) -> u32 {
    0xC800_0000 | to << 18 | step << 16 | chan << 8 | from
}

/// `exp mrt0 v2, v3, off, off done vm` and the end.
const GIVES: [u32; 3] = [0xF800_1803, 0x0302, 0xBF81_0000];
const CENTER: u32 = 1 << 1;
const UV: Element = (1, 0, 1, Some(0), [0, 2], [0, FLOAT, 2]);

#[test]
fn two_steps_between_the_vertices_are_one_input() {
    use crate::clean::{Input, Op, Stage, Stmt};
    let steps = [interpolate(0, 2, 0, 0), interpolate(0, 3, 1, 0), interpolate(1, 2, 0, 1), interpolate(1, 3, 1, 1)];
    let p = crate::read::program(&program(&[&steps[..], &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], CENTER)).unwrap();
    assert_eq!(p.stage, Stage::Pixel { early_depth: false });
    let &[Stmt::Let(whole), Stmt::Do(out)] = p.body(p.main) else { panic!("{p:?}") };
    assert_eq!((p.def(out).op, p.def(out).args[0]), (Op::Output(0), whole));
    let part = |k: usize| p.def(p.def(whole).args[k]).op;
    assert_eq!([part(0), part(1)], [0, 1].map(|part| Op::Input(Input::Parameter { number: 0, part })));
}

#[test]
fn an_input_of_one_vertex_keeps_its_type() {
    use crate::clean::{Input, Op};
    // `p0` of an integer that no one interpolates, as bits in a float target.
    let steps = [interpolate(2, 2, 0, 2), interpolate(2, 3, 1, 2)];
    let whole: Element = (1, 0, 1, Some(0), [0, 2], [0, 1, 1]);
    let p = crate::read::program(&program(&[&steps[..], &GIVES].concat(), whole, [6, 0, 3, 0, 0, 0, 0, 1], CENTER)).unwrap();
    let input = Op::Input(Input::Parameter { number: 0, part: 1 });
    assert!(p.values.iter().any(|d| d.op == input && d.ty == Ty::one(Scalar::U32)));
}

#[test]
fn an_interpolation_that_is_not_as_declared_is_refused() {
    let read = |steps: &[u32], filled| {
        let file = program(&[steps, &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], filled);
        crate::read::program(&file).unwrap_err().name()
    };
    let steps = [interpolate(0, 2, 0, 0), interpolate(1, 2, 0, 1), interpolate(0, 3, 1, 0), interpolate(1, 3, 1, 1)];
    // The place of a sample.
    assert_eq!(read(&steps, 1), "an interpolation at another place than declared");
    assert_eq!(read(&steps[..3], CENTER), "the first half of an interpolation read as a number");
    let mixed = [steps[0], interpolate(1, 2, 1, 1), steps[2], steps[3]];
    assert_eq!(read(&mixed, CENTER), "an interpolation without its first half");
}

#[test]
fn a_thrown_away_pixel_and_a_depth_held_to_its_promise() {
    use crate::clean::{Compare, Input, Op, Stmt};
    // `live = exec; vcc = 0 > x; live &= ~vcc`, and the depth is `max(x, z)`:
    // the compiler holds it to its promise, the author did not.
    let code = [
        0xBE84_047E, // s_mov_b64 s[4:5], exec
        0x7C08_0080, // v_cmp_gt_f32 vcc, 0, v0
        0x8A84_6A04, // s_andn2_b64 s[4:5], s[4:5], vcc
        0xBF84_0004, // s_cbranch_scc0
        0x2000_0500, // v_max_f32 v0, v0, v2
        0xF800_1881, // exp mrtz v0, off, off, off done vm
        0,
        0xBF81_0000,
        0xF800_1890, // exp null off, off, off, off done vm
        0,
        0xBF81_0000,
    ];
    let position: Element = (6, 0, 1, Some(0), [0, 4], [3, FLOAT, 5]);
    let depth: Element = (6, 0, 1, None, [0, 1], [19, FLOAT, 0]);
    let mut r = record();
    // It starts with the four words of the place and throws pixels away.
    r.word(0x134, 0xF << 8).word(0x138, 1 << 6);
    let p = crate::read::program(&whole(&code, &r, &[position], &[depth])).unwrap();
    let &[_, Stmt::If { when, then, .. }, Stmt::Do(out)] = p.body(p.main) else { panic!("{p:?}") };
    assert_eq!((p.def(when).op, p.body(then)), (Op::Compare(Compare::FloatLt), &[Stmt::Kill][..]));
    let given = p.def(p.def(out).args[0]);
    assert_eq!((p.def(out).op, given.op), (Op::Output(0), Op::Input(Input::Position(0))));
}

#[test]
fn a_mesh_counts_its_user_data_from_the_ninth_register() {
    const MESH: usize = 0x10 + 0x48;
    const START: usize = 0x68;
    const TABLE: usize = START + 0x54 + 0x450;
    for (slot, known, register) in [(MESH, Slot::Mesh, 17), (0x10 + 0x60, Slot::Compute, 9)] {
        let mut native = Bytes(vec![0; 0x10 + TABLE + 20]);
        native.put(0, b"FSSM").word(4, 0x101);
        (0..0x68).step_by(8).for_each(|at| {
            native.put(0x10 + at, &0xDEAD_BEEF_DEAD_BEEFu64.to_le_bytes());
        });
        native.word(slot, START as u32).word(slot + 4, 0);
        let (mut common, mut stage) = (vec![0; 0x54], vec![0; 0x450]);
        usual(known, &mut common, &mut stage);
        native.put(0x10 + START, &common).put(0x10 + START + 0x54, &stage);
        // One root constant of two words in user data register 9.
        native.word(0x10 + START + 0x28, TABLE as u32).word(0x10 + START + 0x38, 1);
        native.word(0x10 + TABLE + 8, 2).word(0x10 + TABLE + 16, 9);
        let mut part = Bytes(vec![]);
        part.put(0x18, b"XDAT").word(0x1C, 1).word(0x24, 0x0C).word(0x28, 0x30).word(0x2C, native.0.len() as u32).put(0x30, &native.0);
        let facts = facts(b"\0", &[0], [&[], &[], &[]]);
        let n = crate::read::container::native(&container(&[(b"DXIL", part.0), (b"PSV0", facts)])).unwrap();
        assert_eq!((n.params.len(), n.params[0].user_data), (1, register));
    }
}

#[path = "vertex_tests.rs"]
mod vertex_programs;

#[path = "ring_tests.rs"]
mod geometry_programs;

/// `float x; if (uv.x < 0) x = 1; return float2(uv.x, uv.x < 0 ? x : 0);`: what
/// the register had before is the first step of an interpolation nobody
/// finished. Where it is read on every way it is refused.
#[test]
fn a_first_step_left_in_a_register_is_no_number() {
    use crate::clean::{Op, Stmt};
    let code = [
        interpolate(0, 3, 1, 0),
        interpolate(0, 2, 0, 0),
        interpolate(1, 2, 0, 1),
        0x7C08_0480, // v_cmp_gt_f32 vcc, 0, v2
        0xBE80_246A, // s_and_saveexec_b64 s[0:1], vcc
        0xBF88_0001, // s_cbranch_execz +1
        0x7E06_02F2, // v_mov_b32 v3, 1.0
        0xBEFE_0400, // s_mov_b64 exec, s[0:1]
    ];
    let read = |rest: &[u32]| {
        crate::read::program(&program(&[&code[..], rest, &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], CENTER))
    };
    let p = read(&[0x0206_0680]).unwrap(); // v_cndmask_b32 v3, 0, v3, vcc
    let sets = p.bodies.iter().flatten().filter_map(|s| if let Stmt::Set(_, v) = *s { Some(p.def(v).op) } else { None });
    assert_eq!(sets.collect::<Vec<_>>(), [Op::Constant(0x3F80_0000)]);
    assert_eq!(read(&[]).unwrap_err().name(), "the first half of an interpolation read as a number");
}

/// `(half)(uv.x * uv.y + uv.y)` into the register of the place itself: the half
/// it leaves alone is nobody's.
#[test]
fn a_half_written_over_the_place_in_the_triangle() {
    let code = [
        interpolate(0, 2, 0, 0),
        interpolate(1, 2, 0, 1),
        interpolate(0, 3, 1, 0),
        interpolate(1, 3, 1, 1),
        0xCC21_0000, // v_fma_mixlo_f16 v0, v2, v3, v3
        0x040E_0702,
        0x7E04_1700, // v_cvt_f32_f16 v2, v0
    ];
    crate::read::program(&program(&[&code[..], &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], CENTER)).unwrap();
}

/// `WavePrefixCountBits(uv.x < 0 && uv.y < 0)` in a wave of 64: the two lines
/// that count half the lanes each take the same mask, of two answers.
#[test]
fn two_halves_of_a_mask_of_two_answers() {
    use crate::clean::Op;
    let code = [
        interpolate(0, 2, 0, 0),
        interpolate(1, 2, 0, 1),
        interpolate(0, 3, 1, 0),
        interpolate(1, 3, 1, 1),
        0x7C08_0480, // v_cmp_gt_f32 vcc, 0, v2
        0xBE82_046A, // s_mov_b64 s[2:3], vcc
        0x7C08_0680, // v_cmp_gt_f32 vcc, 0, v3
        0x87EA_026A, // s_and_b64 vcc, vcc, s[2:3]
        0x8780_7E6A, // s_and_b64 s[0:1], vcc, exec
        0xD765_0002, // v_mbcnt_lo_u32_b32 v2, s0, 0
        0x0001_0000,
        0xD766_0002, // v_mbcnt_hi_u32_b32 v2, s1, v2
        0x0002_0401,
    ];
    let p = crate::read::program(&program(&[&code[..], &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], CENTER)).unwrap();
    assert!(p.values.iter().any(|d| d.op == Op::CountBelow));
}

/// The first of those two lines alone: the number of the lanes below among the
/// first 32, not the mask.
#[test]
fn half_a_lane_count_is_a_number_too() {
    use crate::clean::{Compare, Op};
    let code = [
        interpolate(0, 2, 0, 0),
        interpolate(1, 2, 0, 1),
        interpolate(0, 3, 1, 0),
        interpolate(1, 3, 1, 1),
        0x7C08_0480, // v_cmp_gt_f32 vcc, 0, v2
        0x87EA_7E6A, // s_and_b64 vcc, vcc, exec
        0xD765_0002, // v_mbcnt_lo_u32_b32 v2, vcc_lo, 0
        0x0001_006A,
    ];
    let p = crate::read::program(&program(&[&code[..], &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], CENTER)).unwrap();
    let has = |op: Op| p.values.iter().any(|d| d.op == op);
    assert!(has(Op::CountBelow) && has(Op::Compare(Compare::UnsignedLt)) && has(Op::LaneIndex));
}

/// The first step of one interpolation in both arms, the second behind them.
#[test]
fn an_interpolation_begun_on_each_way() {
    let with = |other: u32| {
        let code = [
            interpolate(0, 3, 1, 0),
            interpolate(1, 3, 1, 1),
            0xBF06_8080, // s_cmp_eq_u32 0, 0
            0xBF84_0002, // s_cbranch_scc0 +2
            interpolate(0, 2, 0, 0),
            0xBF82_0001, // s_branch +1
            interpolate(0, 2, other, 0),
            interpolate(1, 2, 0, 1),
        ];
        crate::read::program(&program(&[&code[..], &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], CENTER))
    };
    with(0).unwrap();
    let why = with(1).unwrap_err();
    assert!(why.to_string().contains("without its first half"), "{why}");
}

/// An array in the registers the place in the triangle was in: each element is
/// written, one a turn, and the line that does it keeps the others.
#[test]
fn an_array_where_the_place_was_has_no_element_of_it() {
    let with = |asked: &[u32]| {
        let mut code = vec![
            interpolate(0, 2, 0, 0),
            interpolate(1, 2, 0, 1),
            0x7E06_0302, // v_mov_b32 v3, v2
            0xBE80_0380, // s_mov_b32 s0, 0
            0xBEFC_0300, // s_mov_b32 m0, s0
        ];
        code.extend(asked);
        code.extend([
            0x7E00_8502,                         // v_movreld_b32 v0, v2
            0x8100_8100,                         // s_add_i32 s0, s0, 1
            0xBF06_8200,                         // s_cmp_eq_u32 s0, 2
            0xBF84_FFFB - asked.len() as u32,    // s_cbranch_scc0 to m0
            0x7E04_0300,                         // v_mov_b32 v2, v0
            0x7E06_0301,                         // v_mov_b32 v3, v1
        ]);
        crate::read::program(&program(&[&code[..], &GIVES].concat(), UV, [6, 0, 3, 0, 0, 0, 0, 2], CENTER))
    };
    with(&[]).unwrap();
    // `v_add_f32 v2, v0, v2`: here somebody computes with it.
    let why = with(&[0x0604_0500]).unwrap_err();
    assert!(why.to_string().contains("a place in the triangle"), "{why}");
}
