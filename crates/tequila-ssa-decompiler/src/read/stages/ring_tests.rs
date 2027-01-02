//! The two programs of a geometry pipeline: what the console puts round them,
//! and what they leave for each other and for the rasteriser.

use super::super::record::{Record, geometry, vertex_before_geometry};
use super::super::signature::Signature;
use super::*;
use crate::clean::{Clean, Corners, Input, Interface, Op, Parameter, Semantic, Stage, Stmt, Strip};
use crate::read::container::Native;

const NOTHING: u32 = 0xBF80_0000;
const END: u32 = 0xBF81_0000;
const EMIT: u32 = 0xBF90_0022;
const CUT: u32 = 0xBF90_0012;
const DONE: u32 = 0xBF90_0003;

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The choice of the lanes in s5, whose count is at bit `first`.
fn chooses(first: u32) -> [u32; 5] {
    [0x9405_FF03, 0x0008_0000 | first, 0x92FE_8005, 0xBF06_C005, 0x85FE_7EC1]
}

#[test]
fn what_joins_the_two_programs_is_taken_off() {
    let r = Bytes(vec![0; 0x18C]);
    let own = 0x7E00_0280;
    let mut code = bytes(&[&[NOTHING], &chooses(0)[..], &[own, 0xBF8A_0000, 0xBE80_2006, END]].concat());
    let v = vertex_before_geometry(&r.0, &mut code).unwrap();
    assert!(v.feeds && v.fetched.is_empty());
    assert_eq!(code, bytes(&[[NOTHING; 6].as_slice(), &[own, NOTHING, END, END]].concat()));
    let mut code = bytes(&[&chooses(8)[..], &[own, END]].concat());
    // The lanes of the other program, and a jump that is not at the end.
    assert!(vertex_before_geometry(&r.0, &mut code.clone()).is_err());
    assert!(vertex_before_geometry(&r.0, &mut bytes(&[&chooses(0)[..], &[own, END]].concat())).is_err());
    assert_eq!(geometry(&r.0, &mut code), Ok(Record::Geometry));
    assert_eq!(code, bytes(&[[NOTHING; 5].as_slice(), &[own, END]].concat()));
    // Two instances.
    let mut twice = Bytes(r.0.clone());
    twice.word(0x2C, 9);
    assert!(geometry(&twice.0, &mut code).is_err());
}

#[test]
fn the_facts_say_what_a_geometry_program_takes_and_gives() {
    let mut f = Bytes(facts(b"\0", &[0], [&[], &[], &[]]));
    f.word(4, 7).word(8, 3).word(12, 1).put(4 + 24, &[2, 0, 12, 0]);
    let of = |f: &Bytes| signature(&container(&[(b"PSV0", f.0.clone())])).map(|s| s.geometry);
    assert_eq!(of(&f), Ok(Some(Stage::Geometry { takes: Corners::TriangleAdjacency, vertices: 12, gives: Strip::Lines })));
    f.word(12, 3);
    assert!(of(&f).is_err());
    f.word(4 + 24, 1);
    assert_eq!(of(&f), Ok(None));
}

/// A program given two vertices of one word each, in the second column; it may
/// give two of the same.
fn native(words: &[u32]) -> Native {
    let value = |column| Parameter {
        semantic: Semantic::Named("A".into()),
        index: 0,
        ty: Ty::F32,
        interpolation: Interpolation::Flat,
        place: Some(Place { row: 0, column }),
    };
    // v3 is the place of the second vertex, v2 the number of the lane, v6 the
    // place of what it gives: 32 bytes a lane, from s2 on.
    let starts = [
        [0x3406_00F9, 0x0586_0682].as_slice(),
        &[0xD765_0002, 0x0001_00C1, 0xD766_0002, 0x0002_04C1],
        &[0xD543_0006, 0x0009_4102],
    ];
    Native {
        code: bytes(&[&starts.concat(), words, &[DONE, END]].concat()),
        wave64: true,
        vgprs: 8,
        threads: [0; 3],
        rsrc2: 0,
        params: vec![],
        used: vec![],
        stage: Record::Geometry,
        signature: Signature {
            interface: Interface { inputs: vec![value(1)], outputs: vec![value(1)], primitives: vec![] },
            unwritten: vec![0],
            native_halves: false,
            geometry: Some(Stage::Geometry { takes: Corners::Line, vertices: 2, gives: Strip::Lines }),
        },
        places: vec![],
    }
}

/// `ds_read_b32 v4, v3 offset:4`: the word of the second vertex.
const READ: [u32; 2] = [0xD8D8_0004, 0x0400_0003];

/// `ds_write_b32 v6, v4` at a byte.
fn write(at: u32) -> [u32; 2] {
    [0xD834_0000 | at, 0x0000_0406]
}

fn effects(p: &Clean) -> Vec<Op> {
    p.body(p.main).iter().filter_map(|s| if let Stmt::Do(v) = s { Some(p.def(*v).op) } else { None }).collect()
}

#[test]
fn a_vertex_is_given_from_its_place_in_group_memory() {
    let words = [&READ[..], &write(4), &write(20), &[EMIT, EMIT, CUT]].concat();
    let p = crate::read::clean(&native(&words)).unwrap();
    assert_eq!(effects(&p), [Op::Output(0), Op::Emit, Op::Output(0), Op::Emit, Op::Cut]);
    let corner = Op::Input(Input::AtVertex { number: 0, vertex: 1, part: 0 });
    let given = p.body(p.main).iter().filter_map(|s| if let Stmt::Do(v) = s { Some(p.def(*v)) } else { None });
    given.filter(|d| d.op == Op::Output(0)).for_each(|d| assert_eq!(p.def(d.args[0]).op, corner));
}

#[test]
fn a_vertex_out_of_order_is_refused() {
    let read = |lines: &[&[u32]]| crate::read::clean(&native(&lines.concat())).map(|p| effects(&p)).map_err(|e| e.name());
    let refused = |why: &str| Err(why.to_string());
    assert_eq!(read(&[&READ, &[EMIT]]), refused("a vertex that is given before it is whole"));
    assert_eq!(read(&[&READ, &write(4), &[EMIT], &write(4)]), refused("a vertex that changes after it was given"));
    assert_eq!(read(&[&READ, &write(36), &[EMIT]]), refused("a vertex outside the thread's own part"));
    // Another stream.
    assert_eq!(read(&[&READ, &write(4), &[EMIT | 1 << 8]]), refused("a geometry program that gives to several streams"));
    // `v_cmpx_lt_f32 exec, 0, v4`, then a way round the first vertex.
    let some = [0x7C22_0880, 0xBF88_0003];
    let on = [0xBEFE_04C1];
    let late = read(&[&READ, &some, &write(4), &[EMIT], &on, &write(20), &[EMIT]]);
    assert_eq!(late, refused("vertices that a geometry program gives on some of its ways"));
}
