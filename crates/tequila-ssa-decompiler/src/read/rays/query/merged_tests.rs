use super::super::super::super::lift::Draft;
use super::super::super::super::values::Graph;
use super::super::super::{Raw, Scene};
use super::*;
use crate::build::{Build, entry};
use crate::clean::{Class, Shape};

/// Two walks go on in one place, where the start of the instance's node is the
/// one's or the other's: each way in says whose.
#[test]
fn an_instance_of_one_walk_or_another() {
    let mut b = Build::new([1; 3]);
    b.resource(Class::Read, Shape::Scene, entry(0));
    let make = |b: &mut Build, op, x: Value, k: u32| {
        let k = b.u32(k);
        b.make(op, Ty::U32, &[x, k])
    };
    let [scene, one, other, start, word, leaf] = [(); 6].map(|()| b.make(Op::LaneIndex, Ty::U32, &[]));
    let base = make(&mut b, Op::And, scene, 0xFFFF_FF00);
    let [first, second] = [one, other].map(|pointer| {
        let node = make(&mut b, Op::ShiftRight, pointer, 3);
        let node = make(&mut b, Op::ShiftLeft, node, 6);
        b.make(Op::IntAdd, Ty::U32, &[node, base])
    });
    let low = make(&mut b, Op::Or, start, 60);
    let far = make(&mut b, Op::Or, start, 56);
    let mut p = b.finish();
    p.joins.push(Ty::U32);
    p.values[start.0 as usize].op = Op::Join(Join(0));
    let resource = p.resources[0].clone();
    let lines = p.body(p.main).to_vec();
    let own = [start, low, far, word, leaf];
    let (last, rest) = lines.into_iter().partition(|s| matches!(s, Stmt::Let(v) if own.contains(v)));
    let nodes = vec![
        DraftNode { lines: rest, exit: DraftExit::Split { when: one, yes: 1, no: 2 }, sets: vec![] },
        DraftNode { lines: vec![], exit: DraftExit::All(3), sets: vec![(3, Join(0), first)] },
        DraftNode { lines: vec![], exit: DraftExit::All(3), sets: vec![(3, Join(0), second)] },
        DraftNode { lines: last, exit: DraftExit::End, sets: vec![] },
    ];
    let graph = Graph::new(vec![vec![]; 4], vec![vec![1, 2], vec![3], vec![3], vec![]]).unwrap();
    let mut d = Draft { p, nodes, graph, broken: vec![], nobodys: Default::default(), left: vec![], first_of_walks: 4, rays: Default::default() };
    d.rays.words.insert(scene, Scene { resource, index: None, word: 0 });
    d.rays.raw.insert(word, Raw { low, high: low, at: 0, place: 0 });
    let read = State { leaf: Some(leaf), part: Some(word), instance: None, scene: None, start: None };
    let open = read.opened(&View::new(&d));
    assert_eq!(open, State { part: None, start: Some(start), ..read });
    for (way, pointer) in [(first, one), (second, other)] {
        let got = State { start: Some(way), ..open }.opened(&View::new(&d));
        assert_eq!(got, State { start: None, instance: Some(pointer), scene: Some(base), ..open });
    }
    // Another word of the instance is no start of a structure.
    d.rays.raw.insert(word, Raw { low: far, high: far, at: 0, place: 0 });
    assert_eq!(read.opened(&View::new(&d)), read);
}
