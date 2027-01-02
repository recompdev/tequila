// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Pixel, vertex and mesh programs as DXIL on the software adapter: they link
//! into a pipeline and draw what the clean programs draw on the processor.
//! Never on the card.
#![cfg(windows)]

#[allow(dead_code, reason = "shared with the unit tests")]
#[path = "common/build.rs"]
mod build;
#[path = "common/compute.rs"]
mod compute;
#[path = "common/draw.rs"]
mod draw;
#[path = "common/host.rs"]
mod host;
#[path = "common/raster.rs"]
mod raster;
#[allow(dead_code, reason = "shared with the tests of compute programs")]
#[path = "common/run.rs"]
mod run;
#[allow(dead_code, reason = "shared with the tests of the validator")]
#[path = "common/stages.rs"]
mod stages;
#[allow(dead_code, reason = "shared with the tests of compute programs")]
#[path = "common/warp.rs"]
mod warp;

use tequila_ssa_decompiler::clean::{Clean, Semantic};
use tequila_ssa_decompiler::engine::{Card, Driver, rectangle_list};
use tequila_ssa_decompiler::read::stages::{narrow::Asks, turns_seen::helpers_take_turns};
use tequila_ssa_decompiler::savings::Savings;
use tequila_ssa_decompiler::write::dxil::{Options, Shader, Waves, Writer};
use raster::{Picture, SIZE};
use run::Memory;
use std::sync::{LazyLock, Mutex};
use warp::Warp;

/// One device, one draw at a time.
static WARP: LazyLock<Mutex<Warp>> = LazyLock::new(|| Mutex::new(Warp::new()));

const CLEAR: [f32; 4] = [2.0, 3.0, 4.0, 5.0];

/// A vertex by its place on the screen in pixels, its depth, its `w`, its
/// place in the texture, a value along the screen and a number.
fn vertex(x: f32, y: f32, z: f32, w: f32, uv: [f32; 2], along: f32, id: u32) -> [u32; 8] {
    let half = SIZE as f32 / 2.0;
    let f = f32::to_bits;
    [f((x / half - 1.0) * w), f((1.0 - y / half) * w), f(z * w), f(w), f(uv[0]), f(uv[1]), f(along), id]
}

/// Two triangles one over the other, the second seen from behind. No edge goes
/// through the middle of a pixel.
fn vertices() -> Vec<[u32; 8]> {
    vec![
        vertex(1.25, 0.75, 0.5, 1.0, [0.0, 0.0], 0.0, 7),
        vertex(14.75, 3.25, 0.5, 2.0, [1.0, 0.25], 1.0, 8),
        vertex(4.25, 15.25, 0.75, 4.0, [0.5, 2.0], -3.0, 9),
        vertex(15.25, 1.75, 0.625, 1.0, [3.0, 1.0], 2.0, 1000),
        vertex(2.75, 8.25, 0.5, 1.0, [4.0, -1.0], 5.0, 1001),
        vertex(13.25, 14.75, 0.25, 3.0, [0.5, 0.5], 7.0, 1002),
    ]
}

/// Nothing is known of the order of WARP's lanes.
fn write(p: &Clean) -> Shader {
    let waves = Waves { least: 4, most: 4, name_32: false };
    Writer::default().write(p, &warp::HOST, &Options { waves, quads_in_line: false, ..host::OPTIONS }).unwrap()
}

fn memory(words: Vec<u32>) -> [Memory; 2] {
    [Memory { buffers: vec![words], ..Memory::default() }, Memory::default()]
}

/// Both pictures, with the vertices in front. A geometry program is one that
/// changes nothing: the picture on the processor is made without it.
fn both(front: &Clean, middle: Option<draw::Written>, pixel: &Clean, words: Vec<u32>) -> [Picture; 2] {
    let (a, b) = (write(front), write(pixel));
    let mut used = memory(words);
    let mut same = used.clone();
    let got = WARP.lock().unwrap_or_else(|e| e.into_inner()).draw([(front, &a), (pixel, &b)], middle, 6, CLEAR, &mut used);
    [got, raster::draw(front, pixel, 6, CLEAR, &mut same)]
}

/// Floats as near as an interpolation makes them, whole numbers equal.
fn near(got: u32, wanted: u32, floats: bool) -> bool {
    let (a, b) = (f32::from_bits(got), f32::from_bits(wanted));
    got == wanted || floats && (a - b).abs() <= 2e-3 * b.abs().max(1.0)
}

fn compare(front: &Clean, geometry: Option<&Clean>, pixel: &Clean, words: Vec<u32>) {
    let written = geometry.map(write);
    compare_with(front, geometry.zip(written.as_ref()), pixel, words);
}

fn compare_with(front: &Clean, middle: Option<draw::Written>, pixel: &Clean, words: Vec<u32>) {
    let [got, wanted] = both(front, middle, pixel, words);
    let floats: Vec<bool> =
        pixel.interface.outputs.iter().filter(|a| a.semantic == Semantic::Target).map(|a| a.ty.scalar.is_float()).collect();
    let mut wrong = Vec::new();
    for at in 0..SIZE * SIZE {
        let place = [at % SIZE, at / SIZE];
        for (n, &floats) in floats.iter().enumerate() {
            let (a, b) = (got.targets[n][at], wanted.targets[n][at]);
            if !(0..4).all(|k| near(a[k], b[k], floats)) {
                let show = |v: [u32; 4]| if floats { format!("{:?}", v.map(f32::from_bits)) } else { format!("{v:?}") };
                wrong.push(format!("target {n} at {place:?}: {} for {}", show(a), show(b)));
            }
        }
        if (got.depth[at] - wanted.depth[at]).abs() > 1e-5 {
            wrong.push(format!("depth at {place:?}: {} for {}", got.depth[at], wanted.depth[at]));
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong[..wrong.len().min(12)].join("\n"));
    assert!(wanted.depth.iter().filter(|&&d| d < 1.0).count() > 20, "hardly anything is drawn");
}

fn pixels() -> Vec<(&'static str, Clean)> {
    let mut all = vec![
        ("inputs", stages::inputs()),
        ("killed", stages::killed()),
        ("place in the quad", stages::place_in_quad()),
        ("depth", stages::depth(Semantic::Depth)),
        ("nearer", stages::depth(Semantic::DepthGreaterEqual)),
        ("turns", stages::turns()),
    ];
    if WARP.lock().unwrap_or_else(|e| e.into_inner()).has_barycentrics() {
        all.push(("corners", stages::corners()));
    }
    all
}

#[test]
fn a_vertex_and_a_pixel_program_draw() {
    for (name, pixel) in pixels() {
        println!("{name}");
        compare(&stages::vertex(), None, &pixel, vertices().concat());
    }
}

/// [`stages::live_turns`], with helper lanes kept out of its least loop as the
/// console does it: where only live lanes run, or by a mask.
fn live_turns(asks: Asks, give_up: bool) -> Clean {
    let mut p = stages::live_turns(give_up);
    helpers_take_turns(&mut p, || Ok(vec![(stages::FIRST, Asks::Live), (stages::LEAST, asks)])).unwrap();
    assert!(p.helpers_count);
    p
}

/// The most turns each of its loops took.
fn most_turns(got: &Picture) -> [u32; 2] {
    let drawn = got.targets[0].iter().filter(|v| **v != CLEAR.map(f32::to_bits));
    let seen: Vec<[u32; 4]> = drawn.map(|v| v.map(|w| f32::from_bits(w) as u32)).collect();
    [1, 2].map(|n| seen.iter().map(|v| v[n]).max().unwrap())
}

/// Helper lanes that are left alone in a loop leave it too, where the console
/// would not run them; where it would, it never ends, and the loop here gives up.
#[test]
fn helper_lanes_alone_find_the_end_of_a_loop() {
    // Two columns in a quad: two turns.
    for (asks, turns) in [(Asks::Narrow, 2), (Asks::Live, stages::GIVES_UP)] {
        let p = live_turns(asks, true);
        compare(&stages::vertex(), None, &p, vertices().concat());
        let [got, _] = both(&stages::vertex(), None, &p, vertices().concat());
        assert_eq!(most_turns(&got), [2, turns]);
    }
}

/// The same loop that does not give up by itself: the writer's limit ends it.
/// The processor, which has none, does not run it.
#[test]
fn a_loop_nothing_ends_is_ended_in_a_pixel_program() {
    let (front, pixel) = (stages::vertex(), live_turns(Asks::Live, false));
    let (a, b) = (write(&front), write(&pixel));
    let mut used = memory(vertices().concat());
    let got = WARP.lock().unwrap_or_else(|e| e.into_inner()).draw([(&front, &a), (&pixel, &b)], None, 6, CLEAR, &mut used);
    let [first, least] = most_turns(&got);
    assert!(first == 2 && (256..=4097).contains(&least), "{first} and {least} turns");
}

/// It gives each triangle twice, one over the other: the second one is not in
/// front of the first.
#[test]
fn a_geometry_program_hands_its_triangles_on() {
    compare(&stages::vertex(), Some(&stages::geometry()), &stages::inputs(), vertices().concat());
}

/// The words `stages::mesh` reads: the counts, the triangles with a colour
/// each, the vertices.
fn meshlet() -> Vec<u32> {
    let mut words = vec![0; 1024 / 4];
    words[..2].copy_from_slice(&[6, 2]);
    words[4..12].copy_from_slice(&[0, 1, 2, 0xAABB, 3, 4, 5, 0xCCDD]);
    words.extend(vertices().concat());
    words
}

#[test]
fn a_mesh_and_a_pixel_program_draw() {
    if !WARP.lock().unwrap_or_else(|e| e.into_inner()).has_mesh() {
        println!("this software adapter has no mesh programs");
        return;
    }
    for (name, pixel) in pixels().into_iter().chain([("primitives", stages::primitives())]) {
        println!("{name}");
        compare(&stages::mesh(), None, &pixel, meshlet());
    }
}

/// A killed pixel leaves nothing in memory, from its kill on.
#[test]
fn a_killed_pixel_stores_nothing_after() {
    let pixel = stages::stores();
    let (front, words) = (stages::vertex(), vertices().concat());
    let (a, b) = (write(&front), write(&pixel));
    let mut used = memory(words);
    used[1].buffers.push(vec![0; 2 * SIZE * SIZE]);
    let mut same = used.clone();
    WARP.lock().unwrap_or_else(|e| e.into_inner()).draw([(&front, &a), (&pixel, &b)], None, 6, CLEAR, &mut used);
    raster::draw(&front, &pixel, 6, CLEAR, &mut same);
    assert_eq!(used[1].buffers[0], same[1].buffers[0]);
    let count = |half: usize| same[1].buffers[0][half * SIZE * SIZE..][..SIZE * SIZE].iter().filter(|&&w| w > 0).count();
    assert!(count(1) > 20 && count(0) > count(1) + 20, "{} before and {} after", count(0), count(1));
}

const CARD: Card = Card { driver: Driver::Other, lanes: (4, 4), fused_by_name: false, last_view: None, points_cut: false, savings: Savings::ALL };

/// The geometry program the host puts between two written ones.
fn rectangle(front: &Shader, pixel: &Shader) -> Shader {
    let dxil = rectangle_list(&front.dxil, Some(&pixel.dxil), CARD, &mut Writer::default()).unwrap();
    Shader { dxil, bindings: vec![] }
}

/// Two rectangles by three corners each, in every order. The sides lie between
/// pixels; what goes from corner to corner is a plane, a half too.
#[test]
fn a_rectangle_list_is_drawn_whole() {
    use tequila_ssa_decompiler::clean::{Input, Interpolation, Op, Scalar, Ty};
    const RECTANGLES: [[usize; 4]; 2] = [[2, 3, 9, 13], [10, 1, 15, 6]];
    let flat = Interpolation::Flat;
    let mut read = stages::between()[1..5].to_vec();
    read.push(stages::parameter(Semantic::PrimitiveId, 0, Ty::U32, flat, Some((3, 3))));
    let out = vec![stages::target(0, stages::FLOAT4), stages::target(1, Ty::of(Scalar::U32, 4))];
    let pixel = stages::pixel(read, out, |b| {
        let [u, v, half, along] = [(0, 0), (0, 1), (1, 1), (2, 0)].map(|(n, k)| stages::part(b, n, k));
        let half = b.make(Op::FromHalf, Ty::F32, &[half]);
        let smooth = stages::vector(b, [u, v, half, along]);
        b.write(Op::Output(0), &[smooth]);
        let (id, number, none) = (stages::part(b, 3, 0), b.input(Input::PrimitiveId, Ty::U32), b.u32(0));
        let flat = stages::vector(b, [id, number, none, none]);
        b.write(Op::Output(1), &[flat]);
    });
    let plane = |x: f32, y: f32| ([x / 4.0, 1.0 + y / 8.0], x - 2.0 * y);
    let front = stages::vertex();
    let (a, b) = (write(&front), write(&pixel));
    let between = (&stages::geometry(), &rectangle(&a, &b));
    for order in 0..64 {
        let order = [order & 3, order >> 2 & 3, order >> 4];
        if order[0] == order[1] || order[1] == order[2] || order[2] == order[0] {
            continue;
        }
        let mut words = vec![];
        for (n, [left, top, right, bottom]) in (0..).zip(RECTANGLES) {
            for (k, corner) in (0..).zip(order) {
                let x = [left, right][corner & 1] as f32;
                let y = [top, bottom][corner >> 1] as f32;
                let (uv, along) = plane(x, y);
                words.extend(vertex(x, y, 0.5, 2.0, uv, along, 100 * (n + 1) + k));
            }
        }
        let warp = WARP.lock().unwrap_or_else(|e| e.into_inner());
        let got = warp.draw([(&front, &a), (&pixel, &b)], Some(between), 6, CLEAR, &mut memory(words));
        for at in 0..SIZE * SIZE {
            let [x, y] = [at % SIZE, at / SIZE];
            let inside = |r: &[usize; 4]| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y);
            let (floats, numbers) = match RECTANGLES.iter().position(inside) {
                Some(n) => {
                    let ([u, v], along) = plane(x as f32 + 0.5, y as f32 + 0.5);
                    ([u, v, v, along], [100 * (n as u32 + 1), n as u32, 0, 0])
                }
                None => (CLEAR, CLEAR.map(|c| c as u32)),
            };
            let same = (0..4).all(|k| near(got.targets[0][at][k], floats[k].to_bits(), true));
            assert!(same, "{order:?} at {x} {y}: {:?} for {floats:?}", got.targets[0][at].map(f32::from_bits));
            assert_eq!(got.targets[1][at], numbers, "{order:?} at {x} {y}");
        }
    }
}

/// Three vertices of different depth in the eye are no corners of a rectangle.
#[test]
fn a_rectangle_list_leaves_another_triangle_as_it_is() {
    let (front, pixel, words) = (stages::vertex(), stages::inputs(), vertices().concat());
    let middle = rectangle(&write(&front), &write(&pixel));
    compare_with(&front, Some((&stages::geometry(), &middle)), &pixel, words);
}

#[test]
fn a_rectangle_list_whose_pixel_asks_for_corners_is_refused() {
    let [front, pixel] = [stages::vertex(), stages::corners()].map(|p| write(&p).dxil);
    let why = rectangle_list(&front, Some(&pixel), CARD, &mut Writer::default()).unwrap_err();
    assert_eq!(why.name, "shader-rectangle-list");
}
