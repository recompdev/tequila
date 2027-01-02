//! Random small graphs, walked with the same choices before and after they
//! become statements.

use super::super::lift::DraftNode;
use super::super::values::Graph;
use super::*;
use std::collections::HashMap;
use crate::build::Build;
use crate::clean::{Compare, Input, Join, Op, Ty, Value, check};

/// Whole numbers without a pattern, the same in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % n
    }
}

/// Per node one line with an effect and one condition.
fn draft(exits: &[Vec<usize>]) -> Option<(Draft, Vec<Value>)> {
    let mut b = Build::new([1; 3]);
    let conditions: Vec<Value> = exits.iter().map(|_| b.make(Op::IsFirstLane, Ty::BOOL, &[])).collect();
    let mut p = b.finish();
    let first = std::mem::take(&mut p.bodies[p.main.0 as usize]);
    p.bodies = vec![vec![]];
    p.main = Body(0);
    let line = |n: usize| first.iter().copied().filter(|s| *s == Stmt::Let(conditions[n])).collect();
    let nodes = exits.iter().enumerate().map(|(n, to)| DraftNode {
        lines: line(n),
        exit: match to[..] {
            [] => DraftExit::End,
            [t] => DraftExit::All(t),
            _ => DraftExit::Split { when: conditions[n], yes: to[0], no: to[1] },
        },
        sets: vec![],
    });
    let nodes = nodes.collect();
    let graph = Graph::new(vec![vec![]; exits.len()], exits.to_vec()).ok()?;
    Some((Draft { p, nodes, graph, broken: vec![], nobodys: Default::default(), left: vec![], first_of_walks: 0, rays: Default::default() }, conditions))
}

/// The conditions met on a walk where the `k`-th split goes by `choices[k]`.
fn walk_graph(d: &Draft, of: &[Value], choices: &[bool]) -> Vec<Value> {
    let (mut n, mut met) = (0, vec![]);
    let mut left = choices.iter();
    loop {
        met.push(of[n]);
        n = match d.nodes[n].exit {
            DraftExit::End => return met,
            DraftExit::All(t) => t,
            DraftExit::Split { yes, no, .. } => match left.next() {
                Some(true) => yes,
                Some(false) => no,
                None => return met,
            },
        };
        if met.len() > 200 {
            return met;
        }
    }
}

enum Way {
    On,
    Out,
    Break(Loop),
    Continue(Loop),
}

struct Walk<'a> {
    p: &'a Clean,
    left: std::slice::Iter<'a, bool>,
    met: Vec<Value>,
    /// The flags the graph's own splits do not have.
    joins: HashMap<Join, bool>,
    read: HashMap<Value, bool>,
}

impl Walk<'_> {
    /// A condition of the graph is a choice, once each time it is asked.
    fn ask(&mut self, v: Value) -> Option<bool> {
        let d = self.p.def(v);
        match d.op {
            Op::Constant(c) => Some(c != 0),
            Op::BoolNot => self.ask(d.args[0]).map(|b| !b),
            Op::Join(_) => Some(self.read[&v]),
            _ => self.left.next().copied(),
        }
    }
}

fn walk(w: &mut Walk, b: Body) -> Way {
    for s in w.p.body(b) {
        let way = match *s {
            Stmt::Let(v) => {
                match w.p.def(v).op {
                    Op::Join(j) => {
                        w.read.insert(v, w.joins[&j]);
                    }
                    Op::BoolNot => {}
                    _ => w.met.push(v),
                }
                if w.met.len() > 200 { Way::Out } else { Way::On }
            }
            Stmt::Set(j, v) => match w.ask(v) {
                Some(b) => {
                    w.joins.insert(j, b);
                    Way::On
                }
                None => Way::Out,
            },
            Stmt::If { when, then, other } => match w.ask(when) {
                Some(yes) => walk(w, if yes { then } else { other }),
                None => Way::Out,
            },
            Stmt::Loop { name, body } => loop {
                match walk(w, body) {
                    Way::On => {}
                    Way::Continue(l) if l == name => {}
                    Way::Break(l) if l == name => break Way::On,
                    way => break way,
                }
            },
            Stmt::Break(l) => Way::Break(l),
            Stmt::Continue(l) => Way::Continue(l),
            _ => Way::Out,
        };
        if !matches!(way, Way::On) {
            return way;
        }
    }
    Way::On
}

#[test]
fn statements_go_the_way_of_the_graph() {
    let mut dice = Dice(1);
    let (mut made, mut refused) = (0, 0);
    for _ in 0..8000 {
        let n = 3 + dice.roll(8);
        let exits: Vec<Vec<usize>> = (0..n)
            .map(|k| {
                if k == n - 1 {
                    return vec![];
                }
                // Mostly onwards; at times back.
                let mut to = |_| if k > 0 && dice.roll(5) == 0 { 1 + dice.roll(k) } else { k + 1 + dice.roll(n - 1 - k) };
                let (a, b) = (to(0), to(1));
                if a == b { vec![a] } else { vec![a, b] }
            })
            .collect();
        let Some((d, of)) = draft(&exits) else { continue };
        let Ok(p) = structure(&d) else {
            refused += 1;
            continue;
        };
        made += 1;
        assert_eq!(check::check(&p), Ok(()), "{exits:?}");
        for _ in 0..8 {
            let choices: Vec<bool> = (0..40).map(|_| dice.roll(2) == 0).collect();
            let mut w = Walk { p: &p, left: choices.iter(), met: vec![], joins: HashMap::new(), read: HashMap::new() };
            walk(&mut w, p.main);
            assert_eq!(w.met, walk_graph(&d, &of, &choices), "{exits:?}");
        }
    }
    assert!(refused <= made / 1000 && made > 6000, "{made} made, {refused} refused");
}

/// How often each node's line stands in the text, and how many flags it has.
fn count(p: &Clean, of: &[Value]) -> (Vec<usize>, usize) {
    let lets: Vec<Op> = p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = s { Some(p.def(*v).op) } else { None }).collect();
    let texts = of.iter().map(|&v| p.bodies.iter().flatten().filter(|s| **s == Stmt::Let(v)).count()).collect();
    (texts, lets.iter().filter(|op| matches!(op, Op::Join(_))).count())
}

#[test]
fn two_questions_before_one_body_leave_it_once() {
    // `if (0 || 1) 2; 3`
    let (d, of) = draft(&[vec![2, 1], vec![2, 3], vec![3], vec![]]).unwrap();
    let (texts, flags) = count(&structure(&d).unwrap(), &of);
    assert_eq!((texts, flags), (vec![1; 4], 1));
}

#[test]
fn lines_in_front_of_a_loop_stay_there_once() {
    // 1 and 2 end with 3, in front of the loop of 4 and 5; 2 may also go past.
    let (mut d, of) = draft(&[vec![1, 2], vec![3], vec![3, 6], vec![4], vec![5], vec![4, 6], vec![]]).unwrap();
    d.p.joins.push(Ty::BOOL);
    d.nodes[1].sets.push((3, Join(0), of[0]));
    d.nodes[2].sets.push((3, Join(0), of[2]));
    // A line that may be written twice, and that the loop asks.
    let line = &mut d.p.values[of[3].0 as usize];
    (line.op, line.args[0]) = (Op::BoolNot, of[0]);
    d.nodes[5].exit = DraftExit::Split { when: of[3], yes: 4, no: 6 };
    let p = structure(&d).unwrap();
    assert_eq!(check::check(&p), Ok(()));
    assert_eq!(count(&p, &of).0, vec![1; 7]);
}

#[test]
fn lines_that_arms_with_values_of_their_own_end_with_go_back_to_each() {
    // 1 and 2 end with 3, then 4; 2 may also go past it.
    let (mut d, of) = draft(&[vec![1, 2], vec![3], vec![3, 4], vec![4], vec![]]).unwrap();
    d.p.joins.push(Ty::BOOL);
    d.nodes[1].sets.push((3, Join(0), of[0]));
    d.nodes[2].sets.push((3, Join(0), of[2]));
    d.nodes[3].lines.clear();
    let (_, flags) = count(&structure(&d).unwrap(), &of);
    assert_eq!(flags, 0);
}

/// 1 and 2 end with 3 or go past it to 4, each with a value of its own for 3,
/// whose line may be written twice.
fn shared(asks: [usize; 2], change: impl FnOnce(&mut Draft, Value)) -> (Vec<usize>, usize) {
    let (mut d, of) = draft(&[vec![1, 2], vec![3, 4], vec![3, 4], vec![4], vec![]]).unwrap();
    d.p.joins.push(Ty::BOOL);
    d.nodes[1].sets.push((3, Join(0), of[1]));
    d.nodes[2].sets.push((3, Join(0), of[2]));
    for (n, a) in [1, 2].into_iter().zip(asks) {
        d.nodes[n].exit = DraftExit::Split { when: of[a], yes: 3, no: 4 };
    }
    let line = &mut d.p.values[of[3].0 as usize];
    (line.op, line.args[0]) = (Op::BoolNot, of[0]);
    change(&mut d, of[3]);
    count(&structure(&d).unwrap(), &of)
}

#[test]
fn a_question_that_every_arm_asks_is_asked_once_behind_them() {
    // Written again the line has a new name.
    assert_eq!(shared([1, 2], |_, _| {}).0[3], 0);
    assert_eq!(shared([0, 0], |_, _| {}), (vec![1; 5], 0));
}

/// How often node 3 of [`shared`] is written when it does `own` to a buffer and
/// one arm does `other`; `wave`: the arms are asked of the whole wave.
fn beside(own: &[bool], other: Option<bool>, wave: bool) -> usize {
    use crate::build::{bytes, whole};
    use crate::clean::{Access, AccessId, Bound, Class, Def, Shape, What};
    shared([1, 2], |d, line| {
        let mut b = Build::new([1; 3]);
        let on = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
        d.p.resources.append(&mut b.p.resources);
        let place = d.p.add(Def { op: Op::Constant(0), ty: Ty::U32, args: [Value::NONE; 4], ..*d.p.def(line) });
        let mut access = |store: bool| {
            let what = if store { What::Store { mask: 1, data: place } } else { What::Load { mask: 1, level: None } };
            d.p.accesses.push(Access { on: Some(whole(on)), at: bytes(place, 0), what, field: None, coherent: false });
            let op = Op::Access(AccessId(d.p.accesses.len() as u32 - 1));
            let v = d.p.add(Def { op, ty: Ty::U32, args: [Value::NONE; 4], ..*d.p.def(line) });
            if store { Stmt::Do(v) } else { Stmt::Let(v) }
        };
        let own: Vec<Stmt> = own.iter().map(|&s| access(s)).collect();
        let other = other.map(access);
        d.nodes[3].lines.splice(0..0, own);
        d.nodes[1].lines.extend(other);
        if wave {
            for (k, n) in d.nodes.iter_mut().enumerate() {
                if let DraftExit::Split { when, .. } = &mut n.exit {
                    let of = *d.p.def(line);
                    let number = d.p.add(Def { op: Op::Input(Input::GroupId(k as u8)), ty: Ty::U32, args: [Value::NONE; 4], ..of });
                    *when = d.p.add(Def { op: Op::Compare(Compare::IntEq), args: [number, place, Value::NONE, Value::NONE], ..of });
                }
            }
        }
    })
    .0[3]
}

#[test]
fn what_would_read_what_another_arm_stores_is_written_once() {
    assert_eq!([beside(&[false], None, false), beside(&[false], Some(true), false)], [0, 1]);
}

/// Lanes of both arms store at one place: what the shared line stores stays,
/// whichever lane did it. A wave that takes one arm has nobody in the other.
#[test]
fn a_store_behind_a_store_of_an_arm_is_written_once_where_lanes_part() {
    let [store, read] = [true, false];
    assert_eq!(beside(&[store], None, false), 0);
    assert_eq!(beside(&[store], Some(read), false), 1);
    for (own, other) in [(&[store][..], Some(store)), (&[store, store], None)] {
        assert_eq!([beside(own, other, false), beside(own, other, true)], [1, 0], "{own:?}");
    }
}
