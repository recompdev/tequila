//! Small graphics programs, for the validator and for drawing.

use crate::build::{Build, bytes, whole};
use tequila_ssa_decompiler::clean::*;

pub const FLOAT4: Ty = Ty::of(Scalar::F32, 4);
pub const FLOAT2: Ty = Ty::of(Scalar::F32, 2);
pub const HALF2: Ty = Ty::of(Scalar::F16, 2);
pub const SMOOTH: Interpolation = Interpolation::Smooth { perspective: true, at: At::Center };
pub const ON_SCREEN: Interpolation = Interpolation::Smooth { perspective: false, at: At::Center };

pub fn parameter(semantic: Semantic, index: u32, ty: Ty, interpolation: Interpolation, place: Option<(u8, u8)>) -> Parameter {
    Parameter { semantic, index, ty, interpolation, place: place.map(|(row, column)| Place { row, column }) }
}

pub fn named(name: &str, index: u32, ty: Ty, interpolation: Interpolation, row: u8, column: u8) -> Parameter {
    parameter(Semantic::Named(name.into()), index, ty, interpolation, Some((row, column)))
}

pub fn target(index: u32, ty: Ty) -> Parameter {
    parameter(Semantic::Target, index, ty, Interpolation::None, Some((index as u8, 0)))
}

/// What the programs in front give the rasteriser.
pub fn between() -> Vec<Parameter> {
    vec![
        parameter(Semantic::Position, 0, FLOAT4, ON_SCREEN, Some((0, 0))),
        named("TEXCOORD", 0, FLOAT2, SMOOTH, 1, 0),
        named("TEXCOORD", 1, HALF2, SMOOTH, 4, 0),
        named("SCREEN", 0, Ty::F32, ON_SCREEN, 2, 0),
        named("ID", 0, Ty::U32, Interpolation::Flat, 3, 0),
        named("CORNER", 0, FLOAT2, Interpolation::Flat, 3, 1),
    ]
}

/// The words of a vertex: position, texture place, a value along the screen, a
/// number.
pub const VERTEX_WORDS: u32 = 8;

/// The parameters of [`between`] from the words of vertex `n`.
fn outputs(b: &mut Build, words: ResourceId, n: Value, write: impl Fn(&mut Build, u8, Value)) {
    let size = b.u32(4 * VERTEX_WORDS);
    let at = b.make(Op::IntMul, Ty::U32, &[n, size]);
    let position = b.load(whole(words), bytes(at, 0), FLOAT4);
    write(b, 0, position);
    let uv = b.load(whole(words), bytes(at, 16), FLOAT2);
    write(b, 1, uv);
    let half = b.make(Op::ToHalf, HALF2, &[uv]);
    write(b, 2, half);
    let along = b.load(whole(words), bytes(at, 24), Ty::F32);
    write(b, 3, along);
    let id = b.load(whole(words), bytes(at, 28), Ty::U32);
    write(b, 4, id);
    write(b, 5, uv);
}

/// Reads each vertex from a buffer by its number. One more output is declared
/// that no line writes.
pub fn vertex() -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Vertex;
    let id = parameter(Semantic::VertexId, 0, Ty::U32, Interpolation::None, Some((0, 0)));
    let mut out = between();
    out.push(named("NOBODY", 0, Ty::of(Scalar::F32, 3), SMOOTH, 5, 0));
    b.p.interface = Interface { inputs: vec![id], outputs: out, primitives: vec![] };
    let words = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 0 });
    let id = b.input(Input::VertexId, Ty::U32);
    outputs(&mut b, words, id, |b, n, value| b.write(Op::Output(n), &[value]));
    b.finish()
}

/// Gives its triangle twice, each time as a strip of its own. The value along
/// the screen is there for the first two triangles alone.
pub fn geometry() -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Geometry { takes: Corners::Triangle, vertices: 6, gives: Strip::Triangles };
    let mut inputs = between();
    inputs.push(parameter(Semantic::PrimitiveId, 0, Ty::U32, Interpolation::None, None));
    b.p.interface = Interface { inputs, outputs: between(), primitives: vec![] };
    let (id, two, none) = (b.input(Input::PrimitiveId, Ty::U32), b.u32(2), b.f32(0.0));
    let early = b.less(id, two);
    for strip in 0..2 {
        for vertex in 0..3 {
            for (n, p) in (0..).zip(between()) {
                let one = Ty::one(p.ty.scalar);
                let parts: Vec<Value> = (0..p.ty.width).map(|part| b.input(Input::AtVertex { number: n, vertex, part }, one)).collect();
                let whole = match parts[..] {
                    [along] if n == 3 => b.make(Op::Select, one, &[early, along, none]),
                    [one] => one,
                    _ => b.make(Op::Vector, p.ty, &parts),
                };
                b.write(Op::Output(n), &[whole]);
            }
            b.write(Op::Emit, &[]);
        }
        if strip == 0 {
            b.write(Op::Cut, &[]);
        }
    }
    b.finish()
}

/// One thread for each vertex and each triangle. The counts, a colour for each
/// triangle and its vertices are read from the buffer: words 0 and 1, then
/// from byte 16 four for each triangle, then from byte 1024 the vertices.
pub fn mesh() -> Clean {
    const MOST: u32 = 12;
    let mut b = Build::new([16, 1, 1]);
    b.p.stage = Stage::Mesh { threads: [16, 1, 1], vertices: MOST, primitives: 5 };
    let colour = named("COLOUR", 0, Ty::U32, Interpolation::Flat, 0, 0);
    let number = parameter(Semantic::PrimitiveId, 0, Ty::U32, Interpolation::Flat, Some((0, 1)));
    b.p.interface = Interface { inputs: vec![], outputs: between(), primitives: vec![colour, number] };
    let words = b.resource(Class::Read, Shape::Bytes, Bound::Root { slot: 0 });
    let counts = b.load(whole(words), bytes(None, 0), Ty::of(Scalar::U32, 2));
    let [vertices, triangles] = [0, 1].map(|n| b.make(Op::Part(n), Ty::U32, &[counts]));
    b.write(Op::MeshCounts, &[vertices, triangles]);
    let me = b.input(Input::GroupIndex, Ty::U32);
    let mine = b.less(me, vertices);
    b.choose(
        mine,
        |b| {
            let (skip, one) = (b.u32(1024 / (4 * VERTEX_WORDS)), me);
            let n = b.make(Op::IntAdd, Ty::U32, &[one, skip]);
            outputs(b, words, n, |b, n, value| b.write(Op::VertexOutput(n), &[me, value]));
        },
        |_| {},
    );
    let mine = b.less(me, triangles);
    b.choose(
        mine,
        |b| {
            let four = b.u32(4);
            let at = b.make(Op::ShiftLeft, Ty::U32, &[me, four]);
            let of = b.load(whole(words), bytes(at, 16), Ty::of(Scalar::U32, 4));
            let [x, y, z, colour] = [0, 1, 2, 3].map(|n| b.make(Op::Part(n), Ty::U32, &[of]));
            b.write(Op::Triangle, &[me, x, y, z]);
            b.write(Op::PrimitiveOutput(0), &[me, colour]);
            b.write(Op::PrimitiveOutput(1), &[me, me]);
        },
        |_| {},
    );
    b.finish()
}

/// A pixel program with these inputs and outputs, its places in the signature
/// those of [`between`].
pub fn pixel(inputs: Vec<Parameter>, outputs: Vec<Parameter>, f: impl FnOnce(&mut Build)) -> Clean {
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Pixel { early_depth: false };
    b.p.helpers = true;
    b.p.interface = Interface { inputs, outputs, primitives: vec![] };
    f(&mut b);
    b.finish()
}

pub fn part(b: &mut Build, number: u8, part: u8) -> Value {
    let of = b.p.interface.inputs[usize::from(number)].ty.scalar;
    b.input(Input::Parameter { number, part }, Ty::one(of))
}

pub fn vector(b: &mut Build, parts: [Value; 4]) -> Value {
    b.make(Op::Vector, Ty::of(b.p.ty(parts[0]).scalar, 4), &parts)
}

/// Every kind of input, as it is.
pub fn inputs() -> Clean {
    let mut read = between();
    read.push(parameter(Semantic::FrontFace, 0, Ty::BOOL, Interpolation::Flat, Some((3, 3))));
    let out = vec![target(0, FLOAT4), target(1, FLOAT4), target(2, Ty::of(Scalar::U32, 4))];
    pixel(read, out, |b| {
        let position = [0, 1, 2, 3].map(|n| b.input(Input::Position(n), Ty::F32));
        let position = vector(b, position);
        b.write(Op::Output(0), &[position]);
        let (u, v, half, along) = (part(b, 1, 0), part(b, 1, 1), part(b, 2, 1), part(b, 3, 0));
        let half = b.make(Op::FromHalf, Ty::F32, &[half]);
        let smooth = vector(b, [u, v, half, along]);
        b.write(Op::Output(1), &[smooth]);
        let front = b.input(Input::FrontFace, Ty::BOOL);
        let (id, one, two) = (part(b, 4, 0), b.u32(1), b.u32(2));
        let side = b.make(Op::Select, Ty::U32, &[front, one, two]);
        let flat = vector(b, [id, side, one, two]);
        b.write(Op::Output(2), &[flat]);
    })
}

/// Throws every other column away in the middle of the program; the pixels that
/// stay read what the thrown ones compute after that.
pub fn killed() -> Clean {
    let out = vec![target(0, FLOAT4), target(1, FLOAT4)];
    pixel(between(), out, |b| {
        let x = b.input(Input::Position(0), Ty::F32);
        let (one, u, along) = (b.u32(1), part(b, 1, 0), part(b, 3, 0));
        let column = b.make(Op::FloatToUnsigned, Ty::U32, &[x]);
        let odd = b.make(Op::And, Ty::U32, &[column, one]);
        let odd = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[odd, one]);
        b.choose(odd, |b| b.line(Stmt::Kill), |_| {});
        let square = b.make(Op::FloatMul, Ty::F32, &[along, along]);
        let [dx, dy] = [Op::FineDx, Op::FineDy].map(|op| b.make(op, Ty::F32, &[square]));
        let [side, below, across] = [0b10_11_00_01, 0b01_00_11_10, 0b00_01_10_11].map(|k| b.make(Op::QuadSwizzle(k), Ty::F32, &[x]));
        let first = b.make(Op::QuadSwizzle(0b10_10_10_10), Ty::F32, &[x]);
        let slopes = vector(b, [dx, dy, u, first]);
        b.write(Op::Output(0), &[slopes]);
        let helper = b.make(Op::IsHelper, Ty::BOOL, &[]);
        let (zero, ten) = (b.f32(0.0), b.f32(10.0));
        let helper = b.make(Op::Select, Ty::F32, &[helper, ten, zero]);
        // The neighbour in the row was thrown away, or lies outside.
        let neighbour = b.make(Op::QuadSwizzle(0b10_11_00_01), Ty::F32, &[helper]);
        let quad = vector(b, [side, below, across, neighbour]);
        b.write(Op::Output(1), &[quad]);
    })
}

/// Asks the number of its lane for its place in the quad, in front of a kill and
/// behind it, as a pattern of the title does: `(lane + 1) & 3` and `lane >> 1 & 1`.
pub fn place_in_quad() -> Clean {
    pixel(between(), vec![target(0, Ty::of(Scalar::U32, 4))], |b| {
        let [one, three] = [1, 3].map(|k| b.u32(k));
        let me = b.make(Op::LaneIndex, Ty::U32, &[]);
        let next = b.make(Op::IntAdd, Ty::U32, &[me, one]);
        let next = b.make(Op::And, Ty::U32, &[next, three]);
        let odd = b.make(Op::And, Ty::U32, &[me, one]);
        let odd = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[odd, one]);
        b.choose(odd, |b| b.line(Stmt::Kill), |_| {});
        let again = b.make(Op::LaneIndex, Ty::U32, &[]);
        let row = b.make(Op::ShiftRight, Ty::U32, &[again, one]);
        let row = b.make(Op::And, Ty::U32, &[row, one]);
        let beside = b.make(Op::QuadSwizzle(0b10_11_00_01), Ty::U32, &[next]);
        let all = b.make(Op::Vector, Ty::of(Scalar::U32, 4), &[next, row, beside, one]);
        b.write(Op::Output(0), &[all]);
    })
}

/// The corners of the triangle by hand, against the hardware's own.
pub fn corners() -> Clean {
    let mut read = between();
    read.push(parameter(Semantic::Barycentrics, 0, Ty::of(Scalar::F32, 3), SMOOTH, None));
    pixel(read, vec![target(0, FLOAT4), target(1, FLOAT4)], |b| {
        let corner = |b: &mut Build, vertex, part| b.input(Input::AtVertex { number: 5, vertex, part }, Ty::F32);
        let sum = |b: &mut Build, n: u8| {
            let zero = b.f32(0.0);
            (0..3).fold(zero, |sum, vertex| {
                let (weight, value) = (part(b, 6, vertex), corner(b, vertex, n));
                b.make(Op::Fused, Ty::F32, &[weight, value, sum])
            })
        };
        let [u, v] = [0, 1].map(|n| sum(b, n));
        let (x, y) = (part(b, 1, 0), part(b, 1, 1));
        let both = vector(b, [u, v, x, y]);
        b.write(Op::Output(0), &[both]);
        let (flat, last, w, one) = (part(b, 5, 0), corner(b, 2, 0), part(b, 6, 2), b.f32(1.0));
        let more = vector(b, [flat, last, w, one]);
        b.write(Op::Output(1), &[more]);
    })
}

/// A depth of its own, not less than the triangle's, and a mask of the samples.
pub fn depth(semantic: Semantic) -> Clean {
    let depth = parameter(semantic, 0, Ty::F32, Interpolation::None, None);
    let coverage = parameter(Semantic::Coverage, 0, Ty::U32, Interpolation::None, None);
    let mut read = between();
    if depth.semantic != Semantic::Depth {
        read[0].interpolation = Interpolation::Smooth { perspective: false, at: At::Centroid };
    }
    pixel(read, vec![target(0, FLOAT4), depth, coverage], |b| {
        let (u, along, one) = (part(b, 1, 0), part(b, 3, 0), b.f32(1.0));
        let colour = vector(b, [u, along, one, one]);
        b.write(Op::Output(0), &[colour]);
        let (y, quarter, one) = (b.input(Input::Position(1), Ty::F32), b.f32(0.25), b.u32(1));
        let z = b.input(Input::Position(2), Ty::F32);
        let more = b.make(Op::Fused, Ty::F32, &[along, quarter, z]);
        b.write(Op::Output(1), &[more]);
        let row = b.make(Op::FloatToUnsigned, Ty::U32, &[y]);
        let mask = b.make(Op::And, Ty::U32, &[row, one]);
        b.write(Op::Output(2), &[mask]);
    })
}

/// Each lane gets its turn: the values of the wave are taken out one after
/// another, helper lanes with them, and the quad reads what came of it.
pub fn turns() -> Clean {
    pixel(between(), vec![target(0, FLOAT4)], |b| {
        b.p.helpers_count = true;
        let (x, along, nothing) = (b.input(Input::Position(0), Ty::F32), part(b, 3, 0), b.f32(0.0));
        let column = b.make(Op::FloatToUnsigned, Ty::U32, &[x]);
        let found = b.join(nothing);
        b.turns(|b, name| {
            let first = b.make(Op::FirstLane, Ty::U32, &[column]);
            let mine = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[first, column]);
            b.choose(
                mine,
                |b| {
                    let first = b.make(Op::UnsignedToFloat, Ty::F32, &[first]);
                    let value = b.make(Op::FloatMul, Ty::F32, &[first, along]);
                    b.line(Stmt::Set(found, value));
                    b.line(Stmt::Break(name));
                },
                |_| {},
            );
        });
        let found = b.read(found);
        let [dx, dy] = [Op::CoarseDx, Op::CoarseDy].map(|op| b.make(op, Ty::F32, &[found]));
        let all = vector(b, [found, dx, dy, along]);
        b.write(Op::Output(0), &[all]);
    })
}

/// The turns after which the loops of [`live_turns`] give up, if they do. A
/// quad needs one for each of its lanes at most.
pub const GIVES_UP: u32 = 50;

/// The operations that [`live_turns`] asks the wave, by their places.
pub const FIRST: u32 = 1;
pub const LEAST: u32 = 2;

/// Two loops that a lane leaves when its column is the one the wave gives: that
/// of the first lane, whose value the quad reads, and the least one. Gives that
/// slope and, for each loop, the most turns a lane of the quad took.
pub fn live_turns(give_up: bool) -> Clean {
    pixel(between(), vec![target(0, FLOAT4)], |b| {
        let (x, nothing) = (b.input(Input::Position(0), Ty::F32), b.f32(0.0));
        let column = b.make(Op::FloatToUnsigned, Ty::U32, &[x]);
        let mut most = Vec::new();
        let mut slope = nothing;
        for (op, place) in [(Op::FirstLane, FIRST), (Op::Reduce(Scan::UnsignedMin), LEAST)] {
            let (zero, one, last) = (b.u32(0), b.u32(1), b.u32(GIVES_UP));
            let (found, turns) = (b.join(nothing), b.join(zero));
            b.turns(|b, name| {
                let turn = b.read(turns);
                let turn = b.make(Op::IntAdd, Ty::U32, &[turn, one]);
                b.line(Stmt::Set(turns, turn));
                let picked = b.make(op, Ty::U32, &[column]);
                b.p.values[picked.0 as usize].place = place;
                let mine = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[picked, column]);
                b.choose(
                    mine,
                    |b| {
                        let value = b.make(Op::UnsignedToFloat, Ty::F32, &[picked]);
                        b.line(Stmt::Set(found, value));
                        b.line(Stmt::Break(name));
                    },
                    |_| {},
                );
                if give_up {
                    let late = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[turn, last]);
                    b.choose(late, |b| b.line(Stmt::Break(name)), |_| {});
                }
            });
            if op == Op::FirstLane {
                let found = b.read(found);
                slope = b.make(Op::CoarseDx, Ty::F32, &[found]);
            }
            let mut all = b.read(turns);
            for way in [0xB1, 0x4E] {
                let other = b.make(Op::QuadSwizzle(way), Ty::U32, &[all]);
                all = b.make(Op::UnsignedMax, Ty::U32, &[all, other]);
            }
            most.push(b.make(Op::UnsignedToFloat, Ty::F32, &[all]));
        }
        let all = vector(b, [slope, most[0], most[1], x]);
        b.write(Op::Output(0), &[all]);
    })
}

/// What a mesh gives each triangle.
pub fn primitives() -> Clean {
    let colour = named("COLOUR", 0, Ty::U32, Interpolation::Flat, 5, 0);
    let number = parameter(Semantic::PrimitiveId, 0, Ty::U32, Interpolation::Flat, Some((5, 1)));
    let mut read = between();
    read.extend([colour, number]);
    pixel(read, vec![target(0, Ty::of(Scalar::U32, 4))], |b| {
        let (colour, id, number) = (part(b, 6, 0), part(b, 4, 0), b.input(Input::PrimitiveId, Ty::U32));
        let all = vector(b, [colour, number, id, number]);
        b.write(Op::Output(0), &[all]);
    })
}

/// Stores one word for its pixel, is thrown away in every other column, and
/// stores another.
pub fn stores() -> Clean {
    pixel(between(), vec![target(0, FLOAT4)], |b| {
        b.p.helpers = false;
        let words = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        let [x, y] = [0, 1].map(|n| {
            let at = b.input(Input::Position(n), Ty::F32);
            b.make(Op::FloatToUnsigned, Ty::U32, &[at])
        });
        let (one, row, four) = (b.u32(1), b.u32(ROW), b.u32(4));
        let line = b.make(Op::IntMul, Ty::U32, &[y, row]);
        let at = b.make(Op::IntAdd, Ty::U32, &[line, x]);
        let at = b.make(Op::IntMul, Ty::U32, &[at, four]);
        b.store(whole(words), bytes(at, 0), one);
        let odd = b.make(Op::And, Ty::U32, &[x, one]);
        let odd = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[odd, one]);
        b.choose(odd, |b| b.line(Stmt::Kill), |_| {});
        b.store(whole(words), bytes(at, 4 * ROW * ROW), one);
        let (u, one) = (part(b, 1, 0), b.f32(1.0));
        let colour = vector(b, [u, u, u, one]);
        b.write(Op::Output(0), &[colour]);
    })
}

/// Pixels of a row of the picture.
const ROW: u32 = 16;

/// Parameters and flags that no picture here shows, for the validator.
pub fn rare() -> Vec<Clean> {
    let one_word = |semantic| parameter(semantic, 0, Ty::U32, Interpolation::None, None);
    let flat = |semantic, row, column| parameter(semantic, 0, Ty::U32, Interpolation::Flat, Some((row, column)));
    let clip = parameter(Semantic::ClipDistance, 0, FLOAT2, SMOOTH, Some((6, 0)));
    let cull = parameter(Semantic::CullDistance, 0, FLOAT2, SMOOTH, Some((6, 2)));
    let mut all = Vec::new();
    for bound in [Bound::Root { slot: 0 }, Bound::Heap] {
        // Slice and viewport from a vertex, clip distances, a store.
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Vertex;
        let number = |semantic, row| parameter(semantic, 0, Ty::U32, Interpolation::None, Some((row, 0)));
        let vertex = parameter(Semantic::Named("POSITION".into()), 0, FLOAT4, Interpolation::None, Some((2, 0)));
        b.p.interface.inputs = vec![number(Semantic::VertexId, 0), number(Semantic::InstanceId, 1), vertex];
        b.p.interface.outputs = between();
        b.p.interface.outputs.extend([clip.clone(), cull.clone(), flat(Semantic::Layer, 5, 0), flat(Semantic::Viewport, 5, 1)]);
        let words = b.resource(Class::Write, Shape::Bytes, bound.clone());
        let place = b.u32(3);
        let instance = b.input(Input::InstanceId, Ty::U32);
        let on = Binding { resource: words, index: (bound == Bound::Heap).then_some(place), per_lane: false };
        b.store(on, bytes(None, 0), instance);
        let position = [0, 1, 2, 3].map(|n| part(&mut b, 2, n));
        let position = vector(&mut b, position);
        b.write(Op::Output(0), &[position]);
        let half = b.f32(0.5);
        for (n, value) in [(6, half), (7, half), (8, instance), (9, instance)] {
            b.write(Op::Output(n), &[value]);
        }
        all.push(b.finish());
        // Early depth and a store of a pixel.
        let mut p = pixel(between(), vec![target(0, FLOAT4)], |b| {
            let words = b.resource(Class::Write, Shape::Bytes, bound.clone());
            let (place, id) = (b.u32(3), part(b, 4, 0));
            let on = Binding { resource: words, index: (bound == Bound::Heap).then_some(place), per_lane: false };
            b.store(on, bytes(None, 0), id);
        });
        p.stage = Stage::Pixel { early_depth: true };
        all.push(p);
    }
    // What a pixel is given of its samples, its slice and its triangle.
    let at_sample = named("TEXCOORD", 0, FLOAT2, Interpolation::Smooth { perspective: true, at: At::Sample }, 1, 0);
    let sample = parameter(Semantic::SampleIndex, 0, Ty::U32, Interpolation::Flat, None);
    let mut read = vec![at_sample, sample, one_word(Semantic::Coverage), clip, flat(Semantic::Layer, 5, 0), flat(Semantic::Viewport, 5, 1)];
    read.push(flat(Semantic::PrimitiveId, 5, 2));
    let stencil = one_word(Semantic::StencilReference);
    all.push(pixel(read, vec![target(0, Ty::of(Scalar::U32, 4)), target(3, HALF2), stencil], |b| {
        let of = [Input::SampleIndex, Input::Coverage, Input::Layer, Input::Viewport].map(|i| b.input(i, Ty::U32));
        let four = vector(b, of);
        b.write(Op::Output(0), &[four]);
        let sum = [(0, 1), (3, 1)].map(|(n, k)| part(b, n, k));
        let sum = b.make(Op::FloatAdd, Ty::F32, &sum);
        let half = b.make(Op::ToHalf, Ty::one(Scalar::F16), &[sum]);
        b.write(Op::Output(1), &[half]);
        let id = b.input(Input::PrimitiveId, Ty::U32);
        b.write(Op::Output(2), &[id]);
    }));
    // A triangle left out by its own value, and into a slice.
    let mut b = Build::new([1; 3]);
    b.p.stage = Stage::Mesh { threads: [1; 3], vertices: 3, primitives: 1 };
    let left_out = parameter(Semantic::CullPrimitive, 0, Ty::BOOL, Interpolation::None, None);
    b.p.interface = Interface {
        inputs: vec![],
        outputs: vec![between().swap_remove(0)],
        primitives: vec![left_out, flat(Semantic::Layer, 0, 0)],
    };
    let [zero, one, two, three] = [0, 1, 2, 3].map(|n| b.u32(n));
    b.write(Op::MeshCounts, &[three, one]);
    let half = b.f32(0.5);
    for n in [zero, one, two] {
        b.write(Op::VertexOutput(0), &[n, half]);
    }
    b.write(Op::Triangle, &[zero, zero, one, two]);
    let me = b.input(Input::GroupId(0), Ty::U32);
    let out = b.less(two, me);
    b.write(Op::PrimitiveOutput(0), &[zero, out]);
    b.write(Op::PrimitiveOutput(1), &[zero, me]);
    all.push(b.finish());
    // A wave of live lanes beside a read of the quad.
    let mut p = turns();
    p.helpers_count = false;
    all.push(p);
    all
}
