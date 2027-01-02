// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::{CORRECTIONS, OPTIONS, containers::CONTAINERS, cutout_shadows, ray_records};
use crate::corrections::build::{Build, bytes, whole};
use crate::corrections::run::{Memory, Texture, run};
use tequila_ssa_decompiler::{clean::*, improve::improve};

mod drop_fade;
mod fog_lamps;
mod lamp_tiles;
mod light_texels;
mod moving_light;
mod probe_depths;
mod probe_rays;
mod rows;
mod skin_tiles;
mod steady_halos;
mod turned_probes;
mod untraced_neighbours;
mod water_texel;

/// The program as a row gets it.
fn improved(b: Build) -> Clean {
    let mut p = b.finish();
    improve(&mut p).unwrap();
    p
}

fn buffer(b: &mut Build, class: Class) -> Binding {
    whole(b.resource(class, Shape::Bytes, Bound::Root { slot: class as u8 }))
}

/// What a ray met: a triangle of a geometry of a kind.
#[derive(Clone, Copy)]
struct Met {
    material: u32,
    flags: u32,
    /// How much alpha has to be there.
    least: f32,
    /// Two factors and two numbers to add for the picture's coordinates.
    placed: [f32; 4],
    /// The indices are packed; the coordinates have 16 bits.
    small: bool,
    /// Barycentric 0; the other one is 0.
    across: f32,
}

const LEAF: Met = Met { material: 3, flags: 0, least: 0.5, placed: [1.0, 1.0, 0.0, 0.0], small: false, across: 0.25 };

/// The title's question to a candidate, whose answer is stored; 7 of a card.
fn question() -> Clean {
    let q = Query(0);
    let mut b = Build::new([1; 3]);
    let records = whole(b.resource(Class::Read, Shape::Structured { stride: 116 }, Bound::Root { slot: 1 }));
    let out = buffer(&mut b, Class::Write);
    let more = b.make(Op::Proceed(q), Ty::BOOL, &[]);
    let [no, yes, seven] = [0, u32::MAX, 7].map(|k| b.u32(k));
    let says = b.join(no);
    b.choose(
        more,
        |b| {
            let [first, geometry] = [Hit::Contribution, Hit::Geometry]
                .map(|hit| b.make(Op::Hit { query: q, which: Which::Candidate, hit }, Ty::U32, &[]));
            let [mask, card, seven_bits, three] = [0x3FFF, 32, 7, 3].map(|k| b.u32(k));
            let first = b.make(Op::And, Ty::U32, &[mask, first]);
            let index = b.make(Op::IntAdd, Ty::U32, &[first, geometry]);
            let at = |fixed| Address::Element { index, byte: Offset { value: None, fixed } };
            let flags = b.load(records, at(4), Ty::U32);
            let flags = b.make(Op::And, Ty::U32, &[card, flags]);
            let other = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[no, flags]);
            b.choose(
                other,
                |b| {
                    let kind = b.load(records, at(0), Ty::U32);
                    let kind = b.make(Op::And, Ty::U32, &[seven_bits, kind]);
                    let leaf = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[three, kind]);
                    let answer = b.make(Op::Select, Ty::U32, &[leaf, yes, no]);
                    b.line(Stmt::Set(says, answer));
                },
                |b| b.line(Stmt::Set(says, seven)),
            );
        },
        |_| {},
    );
    let answer = b.read(says);
    b.store(out, bytes(None, 0), answer);
    b.finish()
}

/// What the program answers. The picture is 2 texels wide, the left one there
/// and the right one a hole; the coordinate goes from 0 at the first and the
/// third corner to 1 at the second.
fn answered(p: &Clean, met: Met) -> u32 {
    const INDICES: usize = 10;
    let mut p = p.clone();
    // The triangle a query stands at.
    for n in 0..p.values.len() {
        let word = match p.values[n].op {
            Op::Hit { hit: Hit::Contribution | Hit::Geometry, .. } => 1,
            Op::Hit { hit: Hit::Primitive, .. } => 1,
            Op::Hit { hit: Hit::Barycentric(0), .. } => met.across.to_bits(),
            Op::Hit { hit: Hit::Barycentric(_), .. } => 0,
            Op::Proceed(_) => 1,
            _ => continue,
        };
        let d = p.values[n];
        let k = p.add(Def { op: Op::Constant(word), ..d });
        p.values[n] = if d.ty == Ty::BOOL {
            Def { op: Op::BoolOr, args: [k, k, Value::NONE, Value::NONE], ..d }
        } else {
            Def { op: Op::Bits, args: [k, Value::NONE, Value::NONE, Value::NONE], ..d }
        };
    }
    let mut record = [0; 29];
    (record[0], record[1]) = (met.material, met.flags);
    // The slots have bits above their number.
    (record[3], record[4], record[13]) = (1 << 27 | INDICES as u32, 1 << 27 | 11, 1 << 27 | 12);
    record[6] = if met.small { 1 << 31 } else { 2 };
    (17..).zip(met.placed).for_each(|(n, x): (usize, f32)| record[n] = x.to_bits());
    record[21] = met.least.to_bits();
    let mut buffers = vec![vec![]; 13];
    buffers[0] = [[0; 29], [0; 29], record].concat();
    buffers[1] = vec![0; 4];
    buffers[INDICES] = if met.small {
        // One part of two triangles; its list has 2, 3 and 1.
        vec![1, 2, 0, 0, 0, 0, 0, 0, 1 << 7 | 2 << 14, 2 | 3 << 16, 1]
    } else {
        vec![9, 9, 9, 9, 9, 2, 3, 1]
    };
    // Vertex 3 is the second corner. The places of the vertices start at 128.
    buffers[11] = vec![0; 48];
    let (kind, apart) = if met.small { (4, 4) } else { (2, 8) };
    buffers[11][3] = kind | apart << 3 | 128 << 7;
    buffers[11][31] = 2f32.to_bits();
    for n in 0..4 {
        let u = if n == 3 { 1.0f32 } else { 0.0 };
        let at = 32 + n * apart as usize / 4;
        if met.small {
            buffers[11][at] = (u * 0.5 * 32767.0).round() as u32 | 0x2000 << 16;
        } else {
            [buffers[11][at], buffers[11][at + 1]] = [u, 0.5].map(f32::to_bits);
        }
    }
    let mut alpha = [1.0f32, 0.0].into_iter();
    let level = (0..8).map(|n| if n % 4 == 3 { alpha.next().unwrap() } else { 0.3 }.to_bits()).collect();
    let picture = Texture { size: [2, 1, 1], channels: 4, whole: false, levels: vec![level] };
    let mut memory = Memory { buffers, textures: vec![(12, picture)], ..Default::default() };
    run(&p, [1; 3], &mut memory).unwrap();
    memory.buffers[1][0]
}

#[test]
fn what_has_holes_casts_the_shadow_of_its_picture() {
    const HIT: u32 = u32::MAX;
    let title = question();
    let mut p = title.clone();
    assert!(cutout_shadows::repair(&mut p));
    check::check(&p).unwrap();
    let both = |met| [&title, &p].map(|p| answered(p, met));
    let hole = Met { across: 0.75, ..LEAF };
    assert_eq!(both(LEAF), [HIT, HIT], "a leaf");
    assert_eq!(both(hole), [HIT, 0], "beside the leaf, on its card");
    let fence = |met| Met { material: 0x100, ..met };
    assert_eq!(both(fence(LEAF)), [0, HIT], "the wire of a fence");
    assert_eq!(both(fence(hole)), [0, 0], "between the wires");
    let moved = [1.0, 1.0, 0.5, 0.0];
    assert_eq!(both(Met { placed: moved, ..LEAF }), [HIT, 0], "a picture that is moved");
    assert_eq!(both(Met { placed: moved, ..hole }), [HIT, HIT], "and starts again behind its end");
    assert_eq!(both(Met { placed: [3.0, 1.0, 0.0, 0.0], ..LEAF }), [HIT, 0], "one that is smaller");
    for met in [LEAF, hole] {
        let small = Met { small: true, ..met };
        assert_eq!(both(small), both(met), "packed indices and coordinates");
        // The first and the third corner have the same place.
        assert_eq!(both(Met { flags: 0x40, ..small }), both(met), "the other side");
    }
    // The title's own answer: bark, a wall, tinted glass, a strand, a record
    // without buffers, a card.
    for (met, says) in [
        (Met { least: 0.0, ..hole }, HIT),
        (Met { least: 0.0, material: 0, ..LEAF }, 0),
        (Met { material: 0x10000, ..LEAF }, 0),
        (Met { flags: 8, ..hole }, HIT),
        (Met { flags: 0x100, material: 0, ..LEAF }, 0),
        (Met { flags: 0x20, ..hole }, 7),
    ] {
        assert_eq!(both(met), [says; 2], "{:#x} {:#x} {}", met.material, met.flags, met.least);
    }
}

#[test]
fn a_walk_without_the_question_is_refused() {
    let mut p = question();
    assert!(cutout_shadows::repair(&mut p.clone()));
    let twice = Stmt::Let(p.values.iter().position(|d| matches!(d.op, Op::Proceed(_))).map(|n| Value(n as u32)).unwrap());
    p.bodies[0].push(twice);
    let before = p.clone();
    assert!(!cutout_shadows::repair(&mut p));
    assert_eq!(p, before);
}

/// Each lane is a column of the row and stores the place of its record of
/// `size` words; `whole`: the column is one of a pixel.
fn ray_record(row: u32, size: f32, whole: bool) -> Clean {
    let mut b = Build::new([8, 1, 1]);
    let constants = buffer(&mut b, Class::Constants);
    let to = buffer(&mut b, Class::Write);
    let lane = b.input(Input::ThreadInGroup(0), Ty::U32);
    let [row, four] = [row, 4].map(|n| b.u32(n));
    let start = b.load(constants, bytes(None, 4), Ty::U32);
    let column = b.make(Op::IntAdd, Ty::U32, &[start, lane]);
    let zero = b.load(constants, bytes(None, 8), Ty::U32);
    let row = b.make(Op::IntAdd, Ty::U32, &[row, zero]);
    let [mut column, row] = [column, row].map(|n| b.make(Op::UnsignedToFloat, Ty::F32, &[n]));
    if !whole {
        let half = b.f32(0.5);
        column = b.make(Op::FloatAdd, Ty::F32, &[column, half]);
    }
    let width = b.load(constants, bytes(None, 0), Ty::F32);
    // As the title's programs have it, and with a sum of its own.
    let (number, times) = if size == 14.0 {
        let above = b.make(Op::FloatMul, Ty::F32, &[width, row]);
        (b.make(Op::FloatAdd, Ty::F32, &[above, column]), Op::FloatMul)
    } else {
        (b.make(Op::MulAddZero, Ty::F32, &[row, width, column]), Op::FloatMulZero)
    };
    let size = b.f32(size);
    let place = b.make(times, Ty::F32, &[size, number]);
    let place = b.make(Op::FloatToUnsigned, Ty::U32, &[place]);
    let byte = b.make(Op::IntMul, Ty::U32, &[lane, four]);
    b.store(to, bytes(byte, 0), place);
    improved(b)
}

#[test]
fn every_ray_has_a_record_of_its_own_at_4k() {
    let places = |p: &Clean, width: u32, column: u32| {
        let constants = vec![(width as f32).to_bits(), column, 0, 0];
        let mut memory = Memory { buffers: vec![constants, vec![0; 8]], ..Default::default() };
        run(p, [1; 3], &mut memory).unwrap();
        memory.buffers.remove(1)
    };
    // The first and the last row of a picture, and the pixel where the title's
    // own place goes wrong, for records of 3 and of 14.
    let at = [(3, 3840, 0, 0, true), (3, 3840, 1456, 1352, true), (3, 3840, 1456, 1360, false), (3, 3840, 2159, 3832, false)];
    let more = [(3, 2560, 1439, 2552, true), (3, 1920, 1079, 1912, true), (14, 1920, 1079, 1912, true), (14, 2560, 1439, 2552, false)];
    for (size, width, row, column, right) in at.into_iter().chain(more) {
        let title = ray_record(row, size as f32, true);
        let mut p = title.clone();
        assert!(ray_records::repair(&mut p));
        check::check(&p).unwrap();
        let want: Vec<u32> = (0..8).map(|lane| size * (row * width + column + lane)).collect();
        assert_eq!(places(&title, width, column) == want, right, "{size} {width} {row} {column}");
        assert_eq!(places(&p, width, column), want);
        assert!(!ray_records::repair(&mut p), "once");
    }
    // Not the place of a record: a part of a pixel, or a size that is not whole.
    assert!(!ray_records::repair(&mut ray_record(0, 3.0, false)));
    assert!(!ray_records::repair(&mut ray_record(0, 1.5, true)));
}
