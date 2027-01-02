//! What the writer makes of pixel, vertex and mesh programs. `tests/draw.rs`
//! draws them.

#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "../../../tests/common/stages.rs"]
pub(super) mod stages;

use super::tests::OPTIONS;
use super::*;
use crate::build::{Build, whole};
use crate::clean::*;
use stages::{FLOAT4, SMOOTH, between, named, parameter, part, pixel, target, vector};

/// Of a card with waves of four lanes, like the pixels of the tests.
fn written(p: &Clean, by_name: bool) -> Result<(String, Shader), Refused> {
    let host = super::tests::host::Engine::default();
    let waves = Waves { least: 4, most: 4, name_32: false };
    let mut p = p.clone();
    p.wave = 4;
    let mut w = Writer::default();
    let shader = w.write(&p, &host, &Options { waves, fused_by_name: by_name, ..OPTIONS })?;
    Ok((w.module.listing(), shader))
}

fn listing(p: &Clean) -> String {
    written(p, false).unwrap().0
}

fn refused(p: &Clean) -> String {
    written(p, false).unwrap_err().to_string()
}

fn count(text: &str, what: &str) -> usize {
    text.matches(what).count()
}

/// Early depth hangs on it: a program that throws no pixel away has no
/// `discard`, not even for a loop that is stopped.
#[test]
fn a_discard_is_the_authors() {
    for p in [stages::inputs(), stages::turns(), stages::corners(), stages::depth(Semantic::Depth)] {
        assert_eq!(count(&listing(&p), "= discard"), 0);
    }
    let text = listing(&stages::killed());
    assert_eq!(count(&text, "= discard"), 1);
    // The pixel goes on: its neighbours read what it computes after that.
    let after = &text[text.find("= discard").unwrap()..];
    assert!(after.contains("quadOp") && after.contains("unary") && !after[..after.find("quadOp").unwrap()].contains("end"), "{text}");
}

/// The minor number of the shader model, from the head of the program.
fn model(shader: &Shader) -> u32 {
    let at = shader.dxil.windows(4).position(|w| w == b"DXIL").unwrap();
    let head = shader.dxil[at + 8..].windows(4).position(|w| w == b"DXIL").unwrap() + at + 8;
    u32::from_le_bytes(shader.dxil[head - 8..][..4].try_into().unwrap()) & 15
}

#[test]
fn helper_lanes_are_counted_where_the_program_says_so() {
    let mut p = stages::turns();
    assert_eq!(model(&written(&p, false).unwrap().1), 7);
    p.helpers_count = false;
    assert_eq!(model(&written(&p, false).unwrap().1), 6);
    // Nothing looks at the wave: there is nothing to count.
    let mut p = stages::inputs();
    p.helpers_count = true;
    assert_eq!(model(&written(&p, false).unwrap().1), 6);
}

/// The one `mad` of a program, with the option and without.
#[test]
fn a_fused_sum_is_named_in_front_of_the_rasteriser() {
    let fused = |b: &mut Build| {
        let [x, y, z] = [2.0, 3.0, 4.0].map(|x| b.f32(x));
        let sum = b.make(Op::Fused, Ty::F32, &[x, y, z]);
        vector(b, [sum; 4])
    };
    let mut front = Build::new([1; 3]);
    front.p.stage = Stage::Vertex;
    front.p.interface.outputs = vec![named("SUM", 0, FLOAT4, SMOOTH, 0, 0)];
    let sum = fused(&mut front);
    front.write(Op::Output(0), &[sum]);
    let front = front.finish();
    let behind = pixel(vec![], vec![target(0, FLOAT4)], |b| {
        let colour = fused(b);
        b.write(Op::Output(0), &[colour]);
    });
    let codes = |p: &Clean, by_name| {
        let text = written(p, by_name).unwrap().0;
        [46, 47].map(|code| count(&text, &format!("= tertiary.f32 {code},")))
    };
    assert_eq!([codes(&front, true), codes(&front, false)], [[0, 1], [1, 0]]);
    assert_eq!([codes(&behind, true), codes(&behind, false)], [[1, 0], [1, 0]]);
}

/// A depth of a pixel program is one of the places two passes must agree on, but
/// a driver with the name keeps the form it was tried with.
#[test]
fn a_fused_depth_is_rounded_twice_without_the_name() {
    let p = stages::depth(Semantic::Depth);
    let mads = |by_name| count(&written(&p, by_name).unwrap().0, "= tertiary.f32 46,");
    assert_eq!([mads(true), mads(false)], [1, 0]);
}

/// The position is one product and one sum, whatever else a program makes of
/// the same numbers, and whether the console fuses the sum or not; a sum that goes
/// elsewhere may be a `mad`.
#[test]
fn a_position_has_one_spelling() {
    let program = |op: Op, more: bool| {
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Vertex;
        b.p.interface.outputs = vec![between().swap_remove(0), named("SUM", 0, Ty::F32, SMOOTH, 1, 0)];
        let words = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 0 });
        let of = b.load(whole(words), Address::Bytes(Offset { value: None, fixed: 0 }), FLOAT4);
        let [x, y, z, w] = [0, 1, 2, 3].map(|n| b.make(Op::Part(n), Ty::F32, &[of]));
        let sum = b.make(op, Ty::F32, &[x, y, z]);
        let position = vector(&mut b, [sum, y, z, w]);
        b.write(Op::Output(0), &[position]);
        let other = if more { b.make(Op::MulAdd, Ty::F32, &[sum, w, z]) } else { w };
        b.write(Op::Output(1), &[other]);
        listing(&b.finish())
    };
    let [alone, more] = [false, true].map(|more| program(Op::MulAdd, more));
    assert_eq!([false, true].map(|more| program(Op::Fused, more)), [alone.clone(), more.clone()]);
    let sums = |text: &str| ["Mul", "Add", "tertiary"].map(|op| count(text, &format!("= {op}")));
    assert_eq!(sums(&alone), [1, 1, 0], "{alone}");
    assert_eq!(sums(&more), [1, 1, 1], "{more}");
}

/// The runtime wants every output written; of a vertex nobody may read it.
#[test]
fn an_output_no_line_writes_is_0_or_refused() {
    let text = listing(&stages::vertex());
    let nobody = text.lines().filter(|l| l.contains("= storeOutput.f32 5, 6, ")).collect::<Vec<_>>();
    assert_eq!(nobody.len(), 3, "{text}");
    assert!(nobody.iter().all(|l| l.ends_with(", f0")), "{nobody:?}");
    let mut mesh = stages::mesh();
    mesh.interface.outputs.push(named("NOBODY", 0, Ty::F32, SMOOTH, 5, 0));
    let text = listing(&mesh);
    assert_eq!(text.lines().filter(|l| l.contains("storeVertexOutput.f32 171, 6,") && l.ends_with(", f0, %0")).count(), 1, "{text}");
    for b in &mut mesh.bodies {
        b.retain(|s| !matches!(*s, Stmt::Do(v) if matches!(mesh.values[v.0 as usize].op, Op::VertexOutput(_))));
    }
    assert_eq!(refused(&mesh), "a mesh or geometry program with a declared output that no line writes");
}

#[test]
fn a_mesh_that_is_too_large_is_refused() {
    let mut p = stages::mesh();
    p.stage = Stage::Mesh { threads: [16, 1, 1], vertices: 257, primitives: 5 };
    assert_eq!(refused(&p), "a mesh of more than 256 vertices or triangles");
    p.stage = Stage::Mesh { threads: [16, 1, 1], vertices: 256, primitives: 5 };
    p.interface.outputs = (0..9).map(|n| named("WIDE", n, FLOAT4, SMOOTH, n as u8, 0)).collect();
    p.interface.primitives.clear();
    let counts = |v: &Value| p.values[v.0 as usize].op == Op::MeshCounts;
    p.bodies[p.main.0 as usize].retain(|line| matches!(line, Stmt::Let(_)) || matches!(line, Stmt::Do(v) if counts(v)));
    assert_eq!(refused(&p), "a mesh whose outputs take more than 32 KiB");
}

/// D3D12 gives anything of a pixel that does not run the line, the console what
/// its register has: the neighbour is asked in front of the branch. A value
/// that is made in the branch is asked there: a pixel outside never made it.
#[test]
fn a_quad_that_is_taken_apart_is_read_before() {
    let program = |own: bool, inside: bool| {
        pixel(between(), vec![target(0, FLOAT4)], |b| {
            let (x, one) = (part(b, 3, 0), b.f32(1.0));
            let found = b.join(one);
            let read = |b: &mut Build| {
                let x = if inside { b.make(Op::FloatMul, Ty::F32, &[x, x]) } else { x };
                let v = b.make(Op::QuadSwizzle(0b10_11_00_01), Ty::F32, &[x]);
                b.line(Stmt::Set(found, v));
            };
            if own {
                let when = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[x, one]);
                b.choose(when, read, |_| {});
            } else {
                read(b);
            }
            let v = b.read(found);
            let colour = vector(b, [v; 4]);
            b.write(Op::Output(0), &[colour]);
        })
    };
    assert_eq!(count(&listing(&program(false, true)), "= quadOp.f32"), 1);
    let text = listing(&program(true, false));
    assert_eq!(count(&text, "= quadOp.f32"), 1);
    assert!(text.find("= quadOp.f32") < text.find("  if "), "{text}");
    // A question that lost its line is nobody's.
    let mut p = program(true, true);
    let asked = p.values.iter().position(|d| matches!(d.op, Op::QuadSwizzle(_))).unwrap();
    for body in &mut p.bodies {
        body.retain(|s| !matches!(s, Stmt::Let(v) if v.0 as usize == asked) && !matches!(s, Stmt::Set(_, v) if v.0 as usize == asked));
    }
    assert_eq!(count(&listing(&p), "= quadOp.f32"), 0);
    let text = listing(&program(true, true));
    assert_eq!(count(&text, "= quadOp.f32"), 1);
    assert!(text.find("= quadOp.f32") > text.find("  if "), "{text}");
}

/// Which lane is which is the card's choice in a stage without groups, unless
/// it has waves of the console's size alone.
#[test]
fn the_number_of_a_lane_needs_the_waves_of_the_console() {
    let mut p = pixel(vec![], vec![target(0, Ty::U32)], |b| {
        let me = b.make(Op::LaneIndex, Ty::U32, &[]);
        b.write(Op::Output(0), &[me]);
    });
    assert!(written(&p, false).is_ok());
    p.wave = 64;
    let host = super::tests::host::Engine::default();
    assert!(Writer::default().write(&p, &host, &OPTIONS).is_err());
}

/// Group memory without a barrier: on the console the group is one wave.
#[test]
fn a_mesh_that_is_one_wave_needs_waves_of_its_size() {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Mesh { threads: [32, 1, 1], vertices: 3, primitives: 1 };
    b.p.wave = 32;
    b.p.group_bytes = 4;
    let none = b.u32(0);
    b.write(Op::MeshCounts, &[none, none]);
    b.store(None, Address::Bytes(Offset { value: None, fixed: 0 }), none);
    let p = b.finish();
    let on = |least| {
        let waves = Waves { least, most: 64, name_32: false };
        Writer::default().write(&p, &super::tests::host::Engine::default(), &Options { waves, ..OPTIONS }).err().map(|e| e.to_string())
    };
    assert_eq!(on(16).unwrap(), "a mesh whose threads count on one wave of 32 lanes");
    assert_eq!(on(32), None);
}

/// The parameters of the interface in the parts of the container.
#[test]
fn a_signature_lists_what_nobody_reads() {
    let read = vec![named("READ", 0, Ty::F32, SMOOTH, 0, 0), parameter(Semantic::Named("NOT".into()), 7, Ty::F32, SMOOTH, Some((3, 1)))];
    let p = pixel(read, vec![target(2, FLOAT4)], |b| {
        let x = part(b, 0, 0);
        let colour = vector(b, [x; 4]);
        b.write(Op::Output(0), &[colour]);
    });
    let dxil = written(&p, false).unwrap().1.dxil;
    let at = dxil.windows(4).position(|w| w == b"ISG1").unwrap() + 8;
    let word = |n: usize| u32::from_le_bytes(dxil[at + 4 * n..][..4].try_into().unwrap());
    assert_eq!(word(0), 2);
    // Index, row, then the mask of its columns and of those that are read.
    let element = |n: usize| [2, 5, 6].map(|k| word(2 + 8 * n + k));
    assert_eq!([element(0), element(1)], [[0, 0, 0x101], [7, 3, 0x002]]);
}

/// The AMD driver reads a half that a mesh program gives as a `float`: between
/// two stages none goes as a half. What the input assembler gives, and whole
/// numbers of 16 bits, stay what they are.
#[test]
fn a_half_goes_as_a_float_between_two_stages() {
    let half = |row| named("HALF", 0, Ty::of(Scalar::F16, 2), SMOOTH, row, 0);
    let short = named("SHORT", 0, Ty::one(Scalar::U16), Interpolation::Flat, 2, 0);
    // Kind in the signature part: 3 is a float, 4 a whole number of 16 bits, 6 a half.
    let kinds = |shader: &Shader, part: &[u8; 4]| {
        let at = shader.dxil.windows(4).position(|w| w == part).unwrap() + 8;
        let word = |n: usize| u32::from_le_bytes(shader.dxil[at + 4 * n..][..4].try_into().unwrap());
        (0..word(0) as usize).map(|n| word(2 + 8 * n + 4)).collect::<Vec<_>>()
    };
    let of_pixel = pixel(vec![half(1), short], vec![target(0, FLOAT4)], |b| {
        let [x, y] = [0, 1].map(|n| part(b, 0, n));
        let sum = b.make(Op::FloatAdd, Ty::one(Scalar::F16), &[x, y]);
        let whole = part(b, 1, 0);
        let whole = b.make(Op::UnsignedToFloat, Ty::F32, &[whole]);
        let sum = b.make(Op::FromHalf, Ty::F32, &[sum]);
        let colour = vector(b, [sum, whole, sum, sum]);
        b.write(Op::Output(0), &[colour]);
    });
    let (text, shader) = written(&of_pixel, false).unwrap();
    assert_eq!([count(&text, "loadInput.f16"), count(&text, "loadInput.f32"), count(&text, "loadInput.i16")], [0, 2, 1], "{text}");
    assert_eq!(kinds(&shader, b"ISG1"), [3, 4]);

    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Vertex;
    b.p.interface.inputs = vec![half(0)];
    b.p.interface.outputs = vec![between().swap_remove(0), half(1)];
    let [x, y] = [0, 1].map(|n| part(&mut b, 0, n));
    let pair = b.make(Op::Vector, Ty::of(Scalar::F16, 2), &[x, y]);
    let one = b.f32(1.0);
    let position = vector(&mut b, [one; 4]);
    b.write(Op::Output(0), &[position]);
    b.write(Op::Output(1), &[pair]);
    let (text, shader) = written(&b.finish(), false).unwrap();
    assert_eq!([count(&text, "loadInput.f16"), count(&text, "storeOutput.f16"), count(&text, "storeOutput.f32")], [2, 0, 6], "{text}");
    assert_eq!([kinds(&shader, b"ISG1"), kinds(&shader, b"OSG1")], [vec![6], vec![3, 3]]);

    let mesh = stages::mesh();
    assert!(mesh.interface.outputs.iter().any(|a| a.ty.scalar == Scalar::F16));
    let (text, shader) = written(&mesh, false).unwrap();
    assert_eq!(count(&text, "storeVertexOutput.f16"), 0, "{text}");
    assert!(!kinds(&shader, b"OSG1").contains(&6));
}

/// A NaN in a written depth or a colour is seen: the product the console makes 0
/// is held by the smaller and the larger with 0 there, and is plain where a clamp
/// makes a 0 of a NaN.
#[test]
fn a_nan_does_not_reach_the_depth() {
    let program = |to_depth: bool, clamped: bool| {
        let depth = parameter(Semantic::Depth, 0, Ty::F32, Interpolation::None, None);
        pixel(between(), vec![target(0, FLOAT4), depth], |b| {
            let words = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
            let of = b.load(whole(words), Address::Bytes(Offset { value: None, fixed: 0 }), FLOAT4);
            let [x, y] = [0, 1].map(|n| b.make(Op::Part(n), Ty::F32, &[of]));
            let product = b.make(Op::FloatMulZero, Ty::F32, &[x, y]);
            let product = if clamped { b.make(Op::Saturate, Ty::F32, &[product]) } else { product };
            let (colour, depth) = if to_depth { (x, product) } else { (product, x) };
            let colour = vector(b, [colour; 4]);
            b.write(Op::Output(0), &[colour]);
            b.write(Op::Output(1), &[depth]);
        })
    };
    let guards = |to_depth, clamped| {
        let text = listing(&program(to_depth, clamped));
        ["= Select", "binary.f32"].map(|op| count(&text, op))
    };
    assert_eq!([guards(true, false), guards(false, false), guards(false, true)], [[0, 2], [0, 2], [0, 0]]);
}

/// WARP tests the depth first either way, also of a plain compiler's program.
#[test]
fn the_depth_is_tested_first_where_it_is_asked() {
    const EARLY_DEPTH: u64 = 1 << 3;
    let asks = |early_depth| {
        let mut p = stages::stores();
        p.stage = Stage::Pixel { early_depth };
        let host = super::tests::host::Engine::default();
        Writer::default().build(&p, &host, &OPTIONS).unwrap().flags & EARLY_DEPTH != 0
    };
    assert_eq!([asks(false), asks(true)], [false, true]);
}
