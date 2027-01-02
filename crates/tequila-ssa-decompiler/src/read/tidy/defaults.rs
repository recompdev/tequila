//! An arm that only stores values known before the branch: a source gives the
//! variable that value first, and the other arm another one. The compiler
//! writes both the same way, without a block for the arm.

use crate::hash::Map as HashMap;

use super::joins::{alike, read_from_start};
use crate::clean::{Body, Clean, Join, Stmt, Value, each_line};

pub(super) fn defaults(p: &mut Clean) -> bool {
    let mut changed = false;
    let seen = read_from_start(p);
    for b in 0..p.bodies.len() {
        let mut i = 0;
        while let Some(&line) = p.bodies[b].get(i) {
            if let Stmt::If { then, other, .. } = line {
                let arm = [(other, then), (then, other)].into_iter().find(|&(arm, rest)| only_stores(p, arm, rest, &seen));
                if let Some((arm, _)) = arm {
                    let sets = std::mem::take(&mut p.bodies[arm.0 as usize]);
                    let n = sets.len();
                    p.bodies[b].splice(i..i, sets);
                    i += n;
                    changed = true;
                }
            }
            i += 1;
        }
    }
    changed
}

/// Takes out stores of what a variable holds already.
pub(super) fn known(p: &mut Clean) -> bool {
    let mut held = HashMap::default();
    walk(p, p.main, &mut held)
}

fn walk(p: &mut Clean, b: Body, held: &mut HashMap<Join, Value>) -> bool {
    let mut changed = false;
    let lines = std::mem::take(&mut p.bodies[b.0 as usize]);
    let mut out = Vec::with_capacity(lines.len());
    for s in lines {
        match s {
            Stmt::Set(j, v) => {
                if held.get(&j).is_some_and(|&w| alike(p, v, w)) {
                    changed = true;
                    continue;
                }
                held.insert(j, v);
            }
            Stmt::If { then, other, .. } => {
                for arm in [then, other] {
                    changed |= walk(p, arm, &mut held.clone());
                }
                [then, other].into_iter().for_each(|arm| forget(p, arm, held));
            }
            Stmt::Loop { body, .. } => {
                forget(p, body, held);
                changed |= walk(p, body, &mut held.clone());
            }
            _ => {}
        }
        out.push(s);
    }
    p.bodies[b.0 as usize] = out;
    changed
}

fn forget(p: &Clean, b: Body, held: &mut HashMap<Join, Value>) {
    each_line(p, b, &mut |s| {
        if let Stmt::Set(j, _) = s {
            held.remove(&j);
        }
    });
}

/// Whether `arm` is stores alone, none of a value it makes itself, and `rest`,
/// which runs in its place, leaves nobody what was there before: neither itself
/// nor what comes after it, on any way out.
fn only_stores(p: &Clean, arm: Body, rest: Body, seen: &impl Fn(Body, Join) -> bool) -> bool {
    let joins: Vec<Join> = p.body(arm).iter().filter_map(|s| if let Stmt::Set(j, _) = *s { Some(j) } else { None }).collect();
    if joins.is_empty() || joins.len() != p.body(arm).len() || p.body(rest).is_empty() {
        return false;
    }
    !joins.iter().any(|&j| seen(rest, j))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Input, Op, Ty};

    fn sets(p: &Clean, b: Body) -> usize {
        p.body(b).iter().filter(|s| matches!(s, Stmt::Set(..))).count()
    }

    #[test]
    fn an_arm_of_known_values_comes_before_the_branch() {
        let mut b = Build::new([8, 8, 1]);
        let (thread, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
        let j = b.join(one);
        let few = b.less(thread, one);
        b.choose(few, |b| {
            let v = b.make(Op::IntAdd, Ty::U32, &[thread, thread]);
            b.line(Stmt::Set(j, v));
        }, |b| b.line(Stmt::Set(j, zero)));
        let mut p = b.finish();
        assert!(defaults(&mut p));
        assert_eq!(sets(&p, p.main), 2);
        assert!(matches!(p.body(p.main).last(), Some(&Stmt::If { other, .. }) if p.body(other).is_empty()));
        assert!(!defaults(&mut p));
    }

    /// The other arm goes on from the value before the branch.
    #[test]
    fn a_value_the_other_arm_reads_is_not_written_over() {
        let mut b = Build::new([8, 8, 1]);
        let (thread, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
        let j = b.join(one);
        let few = b.less(thread, one);
        b.choose(few, |b| {
            let old = b.read(j);
            let v = b.make(Op::IntAdd, Ty::U32, &[old, thread]);
            b.line(Stmt::Set(j, v));
        }, |b| b.line(Stmt::Set(j, zero)));
        assert!(!defaults(&mut b.finish()));
    }

    /// The other arm leaves the loop with the value from before the branch.
    #[test]
    fn a_value_read_after_the_loop_is_not_written_over() {
        let mut b = Build::new([8, 8, 1]);
        let (thread, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
        let j = b.join(one);
        let few = b.less(thread, one);
        b.turns(|b, l| {
            b.choose(few, |b| b.line(Stmt::Break(l)), |b| b.line(Stmt::Set(j, zero)));
        });
        let v = b.read(j);
        let last = b.join(zero);
        b.line(Stmt::Set(last, v));
        assert!(!defaults(&mut b.finish()));
    }

    #[test]
    fn a_value_held_already_is_not_stored_again() {
        let mut b = Build::new([8, 8, 1]);
        let (thread, zero, one) = (b.input(Input::GroupIndex, Ty::U32), b.u32(0), b.u32(1));
        let j = b.join(zero);
        let few = b.less(thread, one);
        b.choose(few, |b| b.line(Stmt::Set(j, zero)), |b| b.line(Stmt::Set(j, one)));
        // Either may be there now.
        b.line(Stmt::Set(j, zero));
        let mut p = b.finish();
        assert!(known(&mut p));
        assert_eq!(p.bodies.iter().flatten().filter(|s| matches!(s, Stmt::Set(..))).count(), 3);
    }
}
