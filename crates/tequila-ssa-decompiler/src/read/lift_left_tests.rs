//! What is no number and stays in a register that nobody reads.

use super::super::super::values::Graph;
use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::{Class, Shape};

/// A loop of `turns` turns that gives a register its number in turn `fills`,
/// and an effect that reads it behind the loop. Before, the register holds a
/// number on one way and on the other what is none.
fn filled(turns: u32, fills: u32) -> Draft {
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let [none, count, old] = [(); 3].map(|()| b.make(Op::LaneIndex, Ty::U32, &[]));
    let [zero, one, number, fills, turns] = [0, 1, 77, fills, turns].map(|k| b.u32(k));
    let ask = b.make(Op::IsFirstLane, Ty::BOOL, &[]);
    let now = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[count, fills]);
    let new = b.make(Op::Select, Ty::U32, &[now, number, old]);
    let next = b.make(Op::IntAdd, Ty::U32, &[count, one]);
    let done = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[next, turns]);
    b.store(whole(out), bytes(None, 0), new);
    let mut p = b.finish();
    let lines = p.body(p.main).to_vec();
    for (k, v) in [none, count, old].into_iter().enumerate() {
        p.joins.push(Ty::U32);
        p.values[v.0 as usize].op = Op::Join(Join(k as u32));
    }
    let node = |has: &[Value], exit, sets| DraftNode {
        lines: lines.iter().copied().filter(|s| matches!(*s, Stmt::Let(v) if has.contains(&v))).collect(),
        exit,
        sets,
    };
    let (count_of, old_of) = (Join(1), Join(2));
    let mut nodes = vec![
        node(&[ask], DraftExit::Split { when: ask, yes: 1, no: 2 }, vec![]),
        node(&[], DraftExit::All(3), vec![(3, count_of, zero), (3, old_of, zero)]),
        node(&[none], DraftExit::All(3), vec![(3, count_of, zero), (3, old_of, none)]),
        node(
            &[count, old, now, new, next, done],
            DraftExit::Split { when: done, yes: 4, no: 3 },
            vec![(3, count_of, next), (3, old_of, new)],
        ),
        node(&[], DraftExit::End, vec![]),
    ];
    nodes[4].lines = lines.iter().copied().filter(|s| matches!(s, Stmt::Do(_))).collect();
    let graph = Graph::new(vec![vec![]; 5], vec![vec![1, 2], vec![3], vec![3], vec![4, 3], vec![]]).unwrap();
    let broken = vec![(Join(0), Refused::not_yet(4, "no number"))];
    Draft { p, nodes, graph, broken, nobodys: Default::default(), left: vec![], first_of_walks: 5, rays: Default::default() }
}

/// An array whose elements a short loop fills one by one.
#[test]
fn a_short_loop_is_followed_turn_by_turn() {
    let mut d = filled(4, 2);
    // Nothing was left out before the walks: what they leave behind counts too.
    d.left_behind_walks();
    assert_eq!(d.refuse_read(), Ok(()));
    assert_eq!(d.nodes[2].sets.len(), 1);
}

#[test]
fn an_element_that_no_turn_fills_is_refused() {
    let mut d = filled(4, 9);
    d.left_behind_walks();
    assert_eq!(d.refuse_read(), Err(Refused::not_yet(4, "no number")));
}

/// Too many turns to follow: what is known of the count goes, and with it the
/// proof.
#[test]
fn a_long_loop_is_given_up() {
    let mut d = filled(400, 300);
    d.left_behind_walks();
    assert!(d.refuse_read().is_err());
}

/// A word that only the first lane's copy was made of, for nobody.
#[test]
fn a_question_to_other_lanes_that_nobody_reads_asks_for_nothing() {
    let refused = |read: bool| {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, entry(0));
        let none = b.make(Op::LaneIndex, Ty::U32, &[]);
        let first = b.make(Op::FirstLane, Ty::U32, &[none]);
        let one = b.u32(1);
        b.store(whole(out), bytes(None, 0), if read { first } else { one });
        let mut p = b.finish();
        p.joins.push(Ty::U32);
        p.values[none.0 as usize].op = Op::Join(Join(0));
        let nodes = vec![DraftNode { lines: p.body(p.main).to_vec(), ..DraftNode::default() }];
        let graph = Graph::new(vec![vec![]], vec![vec![]]).unwrap();
        let broken = vec![(Join(0), Refused::not_yet(4, "no number"))];
        let d = Draft { p, nodes, graph, broken, nobodys: Default::default(), left: vec![], first_of_walks: 1, rays: Default::default() };
        d.refuse_read().is_err()
    };
    assert!(!refused(false));
    assert!(refused(true));
}

/// Registers that hold nothing on one way, each of which a later branch may
/// fill: every set of those still empty is a walk of its own. The effect at the
/// end reads them only where all had a number from the start.
#[test]
fn many_registers_filled_one_by_one_are_followed() {
    const MANY: usize = 14;
    let mut b = Build::new([1; 3]);
    let out = b.resource(Class::Write, Shape::Bytes, entry(0));
    let mut fresh = |n: usize| (0..n).map(|_| b.make(Op::LaneIndex, Ty::U32, &[])).collect::<Vec<_>>();
    let (none, held, old, new) = (fresh(1)[0], fresh(1)[0], fresh(MANY), fresh(MANY));
    let [zero, one, number] = [0, 1, 77].map(|k| b.u32(k));
    let ask = b.make(Op::IsFirstLane, Ty::BOOL, &[]);
    let fills: Vec<Value> = (0..MANY).map(|_| b.make(Op::IsFirstLane, Ty::BOOL, &[])).collect();
    let full = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[held, one]);
    let mut last = vec![full];
    let mut sum = zero;
    for &v in &new {
        let read = b.make(Op::Select, Ty::U32, &[full, v, zero]);
        sum = b.make(Op::IntAdd, Ty::U32, &[sum, read]);
        last.extend([read, sum]);
    }
    b.store(whole(out), bytes(None, 0), sum);
    let mut p = b.finish();
    let lines = p.body(p.main).to_vec();
    for (k, &v) in [none, held].iter().chain(&old).chain(&new).enumerate() {
        p.joins.push(Ty::U32);
        p.values[v.0 as usize].op = Op::Join(Join(k as u32));
    }
    let (olds, news) = (|k: usize| Join((2 + k) as u32), |k: usize| Join((2 + MANY + k) as u32));
    let node = |has: &[Value], exit, sets| DraftNode {
        lines: lines.iter().copied().filter(|s| matches!(*s, Stmt::Let(v) if has.contains(&v))).collect(),
        exit,
        sets,
    };
    let start = |held: Value, v: Value| {
        let sets = (0..MANY).map(|k| (3, olds(k), v)).chain([(3, Join(1), held)]);
        sets.collect::<Vec<_>>()
    };
    let mut nodes = vec![
        node(&[ask], DraftExit::Split { when: ask, yes: 1, no: 2 }, vec![]),
        node(&[], DraftExit::All(3), start(one, number)),
        node(&[none], DraftExit::All(3), start(zero, none)),
    ];
    for k in 0..MANY {
        let (at, next) = (3 + 2 * k, 5 + 2 * k);
        let mut has = if k == 0 { old.clone() } else { vec![new[k - 1]] };
        has.extend((k == 0).then_some(held).into_iter().chain([fills[k]]));
        nodes.push(node(&has, DraftExit::Split { when: fills[k], yes: at + 1, no: next }, vec![(next, news(k), old[k])]));
        nodes.push(node(&[], DraftExit::All(next), vec![(next, news(k), number)]));
    }
    last.push(new[MANY - 1]);
    let mut end = node(&last, DraftExit::End, vec![]);
    end.lines.extend(lines.iter().copied().filter(|s| matches!(s, Stmt::Do(_))));
    nodes.push(end);
    let after = nodes.iter().map(|n| match n.exit {
        DraftExit::All(t) => vec![t],
        DraftExit::Split { yes, no, .. } => vec![yes, no],
        DraftExit::End => vec![],
    });
    let after: Vec<Vec<usize>> = after.collect();
    let first_of_walks = nodes.len();
    let graph = Graph::new(vec![vec![]; nodes.len()], after).unwrap();
    let broken = vec![(Join(0), Refused::not_yet(4, "no number"))];
    let mut d = Draft { p, nodes, graph, broken, nobodys: Default::default(), left: vec![], first_of_walks, rays: Default::default() };
    d.left_behind_walks();
    assert_eq!(d.refuse_read(), Ok(()));
    assert!(d.nodes[2].sets.iter().all(|s| s.1 == Join(1)));
}

/// Two ways bring nothing to one register, and a branch behind them reads it
/// where a second one holds 1. That nobody asks on the first way, which brings
/// 0 there, says nothing about the other if that one brings any number.
#[test]
fn a_way_that_is_clear_stands_only_for_those_that_know_as_much() {
    let refused = |second_is_known: bool| {
        let mut b = Build::new([1; 3]);
        let out = b.resource(Class::Write, Shape::Bytes, entry(0));
        let [none, old, held, any] = [(); 4].map(|()| b.make(Op::LaneIndex, Ty::U32, &[]));
        let [zero, one, number] = [0, 1, 77].map(|k| b.u32(k));
        let [first, second] = [(); 2].map(|()| b.make(Op::IsFirstLane, Ty::BOOL, &[]));
        let full = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[held, one]);
        b.store(whole(out), bytes(None, 0), old);
        let mut p = b.finish();
        let lines = p.body(p.main).to_vec();
        for (k, v) in [none, old, held].into_iter().enumerate() {
            p.joins.push(Ty::U32);
            p.values[v.0 as usize].op = Op::Join(Join(k as u32));
        }
        let node = |has: &[Value], exit, sets| DraftNode {
            lines: lines.iter().copied().filter(|s| matches!(*s, Stmt::Let(v) if has.contains(&v))).collect(),
            exit,
            sets,
        };
        let brings = |v: Value, h: Value| vec![(5, Join(1), v), (5, Join(2), h)];
        let mut nodes = vec![
            node(&[none, any, first], DraftExit::Split { when: first, yes: 1, no: 2 }, vec![]),
            node(&[], DraftExit::All(5), brings(none, zero)),
            node(&[second], DraftExit::Split { when: second, yes: 3, no: 4 }, vec![]),
            node(&[], DraftExit::All(5), brings(none, if second_is_known { zero } else { any })),
            node(&[], DraftExit::All(5), brings(number, one)),
            node(&[old, held, full], DraftExit::Split { when: full, yes: 6, no: 7 }, vec![]),
            node(&[], DraftExit::All(7), vec![]),
            node(&[], DraftExit::End, vec![]),
        ];
        nodes[6].lines = lines.iter().copied().filter(|s| matches!(s, Stmt::Do(_))).collect();
        let after = nodes.iter().map(|n| n.exit.targets()).collect();
        let graph = Graph::new(vec![vec![]; nodes.len()], after).unwrap();
        let broken = vec![(Join(0), Refused::not_yet(4, "no number"))];
        let first_of_walks = nodes.len();
        let mut d = Draft { p, nodes, graph, broken, nobodys: Default::default(), left: vec![], first_of_walks, rays: Default::default() };
        d.left_behind_walks();
        d.refuse_read().is_err()
    };
    assert!(!refused(true));
    assert!(refused(false));
}
