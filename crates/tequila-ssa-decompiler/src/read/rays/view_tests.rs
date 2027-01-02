use super::super::super::lift::DraftNode;
use super::super::super::values::Graph;
use super::super::{Raw, Scene};
use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::{Class, Clean, Resource, Shape};

/// A draft of one node with the lines that were built.
fn draft(b: Build, scene: Value, raw: &[(Value, Value)]) -> Draft {
    let p: Clean = b.finish();
    let resource: Resource = p.resources[0].clone();
    let nodes = vec![DraftNode { lines: p.body(p.main).to_vec(), ..DraftNode::default() }];
    let graph = Graph::new(vec![vec![]], vec![vec![]]).unwrap();
    let mut d = Draft { p, nodes, graph, broken: vec![], nobodys: Default::default(), left: vec![], first_of_walks: 0, rays: Default::default() };
    d.rays.words.insert(scene, Scene { resource, index: None, word: 0 });
    d.rays.raw.extend(raw.iter().map(|&(v, low)| (v, Raw { low, high: low, at: 0, place: 0 })));
    d
}

/// Undefined numbers for what a walk holds: a word of the descriptor, a node
/// pointer.
fn start() -> (Build, Value, Value) {
    let mut b = Build::new([1; 3]);
    b.resource(Class::Read, Shape::Scene, entry(0));
    let [scene, pointer] = [(); 2].map(|()| b.make(Op::LaneIndex, Ty::U32, &[]));
    (b, scene, pointer)
}

fn two(b: &mut Build, op: Op, a: Value, k: u32) -> Value {
    let k = b.u32(k);
    b.make(op, Ty::U32, &[a, k])
}

#[test]
fn an_address_is_a_node_and_bytes_in_it() {
    let (mut b, scene, pointer) = start();
    let base = two(&mut b, Op::And, scene, 0xFFFF_FF00);
    let node = two(&mut b, Op::ShiftRight, pointer, 3);
    let node = two(&mut b, Op::ShiftLeft, node, 6);
    let sum = b.make(Op::IntAdd, Ty::U32, &[node, base]);
    let low = two(&mut b, Op::Or, sum, 52);
    let odd = two(&mut b, Op::ShiftLeft, pointer, 6);
    let odd = b.make(Op::IntAdd, Ty::U32, &[odd, base]);
    let d = draft(b, scene, &[]);
    let v = View::new(&d);
    let place = v.place(low).unwrap();
    assert_eq!((place.base, place.node, place.at, place.typed), (Base::Scene(scene), Some(pointer), 52, false));
    // With the node's type still in it, it is no such address.
    assert_eq!(v.place(odd), None);
}

/// The word with an instance's number has flags in its high byte.
#[test]
fn a_word_whose_high_byte_nobody_reads() {
    let reads = |f: &dyn Fn(&mut Build, Value) -> Value| {
        let (mut b, scene, word) = start();
        let one = b.u32(1);
        let sum = b.make(Op::IntAdd, Ty::U32, &[word, one]);
        let got = f(&mut b, sum);
        let out = b.resource(Class::Write, Shape::Bytes, entry(1));
        b.store(whole(out), bytes(None, 0), got);
        let d = draft(b, scene, &[]);
        View::new(&d).low_only(word, 24)
    };
    assert!(reads(&|b, x| two(b, Op::And, x, 0x3FFF)));
    assert!(reads(&|b, x| two(b, Op::ShiftLeft, x, 8)));
    assert!(!reads(&|b, x| two(b, Op::And, x, 0x1FF_FFFF)));
    assert!(!reads(&|b, x| two(b, Op::ShiftRight, x, 8)));
    // One bit alone, moved down first.
    let bit = |at: u32| {
        move |b: &mut Build, x: Value| {
            let x = two(b, Op::ShiftRight, x, at);
            two(b, Op::And, x, 1)
        }
    };
    assert!(reads(&bit(23)));
    assert!(!reads(&bit(24)));
}

/// A node's triangles share its points: which one is a corner's follows from
/// the triangle and from the order the node's last word gives.
#[test]
fn a_point_is_a_corner_for_every_triangle() {
    let slots = [0x4331_2210u32, 0x422];
    let found = |turn: &dyn Fn(&mut Build, Value) -> Value| {
        let (mut b, scene, pointer) = start();
        let base = two(&mut b, Op::And, scene, 0xFFFF_FF00);
        let node = two(&mut b, Op::ShiftRight, pointer, 3);
        let node = two(&mut b, Op::ShiftLeft, node, 6);
        let sum = b.make(Op::IntAdd, Ty::U32, &[node, base]);
        let (low, word) = (two(&mut b, Op::Or, sum, 60), b.make(Op::LaneIndex, Ty::U32, &[]));
        let triangle = two(&mut b, Op::And, pointer, 7);
        let by = two(&mut b, Op::ShiftLeft, triangle, 3);
        let order = b.make(Op::ShiftRight, Ty::U32, &[word, by]);
        let by = two(&mut b, Op::ShiftLeft, triangle, 2);
        // The three points of the triangle, four bits each.
        let few = b.u32(slots[0]);
        let first = b.make(Op::ShiftRight, Ty::U32, &[few, by]);
        let first = two(&mut b, Op::And, first, 7);
        let next = two(&mut b, Op::IntAdd, by, 16);
        let next = two(&mut b, Op::And, next, 28);
        let next = b.make(Op::ShiftRight, Ty::U32, &[few, next]);
        let next = two(&mut b, Op::And, next, 7);
        let next = two(&mut b, Op::ShiftLeft, next, 4);
        let few = b.u32(slots[1]);
        let last = b.make(Op::ShiftRight, Ty::U32, &[few, by]);
        let last = two(&mut b, Op::And, last, 7);
        let last = two(&mut b, Op::ShiftLeft, last, 8);
        let all = b.make(Op::Or, Ty::U32, &[first, next]);
        let all = b.make(Op::Or, Ty::U32, &[all, last]);
        let by = turn(&mut b, order);
        let by = two(&mut b, Op::ShiftLeft, by, 2);
        let point = b.make(Op::ShiftRight, Ty::U32, &[all, by]);
        let point = two(&mut b, Op::And, point, 7);
        let d = draft(b, scene, &[(word, low)]);
        super::super::corner::corner(&View::new(&d), point, pointer)
    };
    assert_eq!(found(&|b, order| two(b, Op::And, order, 3)), Some(1));
    let second = |b: &mut Build, order| {
        let x = two(b, Op::ShiftRight, order, 2);
        two(b, Op::And, x, 3)
    };
    assert_eq!(found(&second), Some(2));
    assert_eq!(found(&|b, _| b.u32(0)), None);
}
