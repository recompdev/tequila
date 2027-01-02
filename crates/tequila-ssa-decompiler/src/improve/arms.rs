//! A read that both arms of a question make, once in front of it.
//!
//! Where lanes part, the card runs both arms one after the other, and such a
//! read twice. Every lane makes it, whichever way it goes, so in front of the
//! question no lane makes a read it did not make before. It stands there right
//! in front, with the lines its address needs, where both arms have those too.
//!
//! A read stays that its arm comes to behind a wait or a way out, one from a
//! view that can be written where an arm writes, one that looks at its quad,
//! and one whose descriptor is the same for the lanes of an arm alone.
//!
//! A question all lanes answer alike is left as it is: one arm runs there.

use crate::hash::{Map as HashMap, Set as HashSet};

use super::twins::map::Does;
use crate::clean::{Access, Body, Class, Clean, Join, Level, Op, Stmt, Ty, Value, What, each_line};
use crate::edit::replace;
use crate::uniform::{for_all, uniform};

pub(super) fn arms(p: &mut Clean) -> bool {
    let mut same = Same::new(p);
    body(p, p.main, &mut same);
    let moved = replace(p, |v| same.first.get(&v).copied());
    if moved {
        uniform(p);
        for v in same.reads {
            for_all(p, v);
        }
    }
    moved
}

/// Which values are one.
struct Same {
    /// The value of the first arm that stands for one of the second.
    first: HashMap<Value, Value>,
    /// Constants and inputs have no line that gave them one: the first of each.
    leaves: HashMap<Value, Value>,
    /// The reads that moved.
    reads: Vec<Value>,
}

impl Same {
    fn new(p: &Clean) -> Same {
        let mut known = HashMap::default();
        let mut leaves = HashMap::default();
        for v in (0..p.values.len() as u32).map(Value) {
            let d = p.def(v);
            if matches!(d.op, Op::Constant(_) | Op::Input(_)) {
                leaves.insert(v, *known.entry((d.op, d.ty)).or_insert(v));
            }
        }
        Same { first: HashMap::default(), leaves, reads: vec![] }
    }

    fn of(&self, v: Value) -> Value {
        *self.first.get(&v).or_else(|| self.leaves.get(&v)).unwrap_or(&v)
    }
}

/// The inner questions first: what comes out of one may come out of the next.
fn body(p: &mut Clean, b: Body, same: &mut Same) {
    let mut n = 0;
    while n < p.body(b).len() {
        match p.body(b)[n] {
            Stmt::If { when, then, other } => {
                body(p, then, same);
                body(p, other, same);
                if !p.def(when).uniform {
                    let lines = both(p, then, other, same);
                    p.bodies[then.0 as usize].retain(|s| !lines.contains(s));
                    let count = lines.len();
                    p.bodies[b.0 as usize].splice(n..n, lines);
                    n += count;
                }
            }
            Stmt::Loop { body: turn, .. } => body(p, turn, same),
            _ => {}
        }
        n += 1;
    }
}

/// What a line makes, its operands by number.
#[derive(PartialEq)]
enum Made {
    Line(Op, [Value; 4]),
    Read(Access),
}

struct Line {
    made: Made,
    ty: Ty,
    precise: bool,
    v: Value,
}

/// The lines of `then` that go in front, in their order; `same` learns which
/// value of `other` each stands for.
fn both(p: &Clean, then: Body, other: Body, same: &mut Same) -> Vec<Stmt> {
    let reads = |b: Body| p.body(b).iter().any(|&s| matches!(s, Stmt::Let(v) if worth(p, v)));
    if !reads(then) || !reads(other) {
        return vec![];
    }
    let does = [then, other].map(|b| Does::of(p, b));
    let writes = does.iter().flat_map(|d| &d.written).any(Option::is_some);
    let first = arm(p, then, writes, same, &[]);
    let second = arm(p, other, writes, same, &first);
    let mut wanted: HashSet<Value> = second.iter().filter(|l| l.1.is_some_and(|w| worth(p, w))).filter_map(|l| l.1).collect();
    if wanted.is_empty() {
        return vec![];
    }
    // With what each is made from, as far as the arm makes it.
    let made: HashSet<Value> = first.iter().map(|l| l.0.v).collect();
    for l in first.iter().rev() {
        if wanted.contains(&l.0.v) {
            p.each_arg(l.0.v, |a| {
                if made.contains(&a) {
                    wanted.insert(a);
                }
            });
        }
    }
    same.first.extend(second.iter().filter_map(|l| Some((l.0.v, l.1?))).filter(|(_, w)| wanted.contains(w)));
    let moved: Vec<Value> = first.iter().map(|l| l.0.v).filter(|v| wanted.contains(v)).collect();
    same.reads.extend(moved.iter().filter(|&&v| matches!(p.def(v).op, Op::Access(_))));
    moved.into_iter().map(Stmt::Let).collect()
}

/// The lines right in an arm that could as well stand in front of it, each with
/// the one of `with` that makes the same.
fn arm(p: &Clean, b: Body, writes: bool, same: &Same, with: &[(Line, Option<Value>)]) -> Vec<(Line, Option<Value>)> {
    let mut out: Vec<(Line, Option<Value>)> = vec![];
    // Joins filled here, and values of lines that stay.
    let (mut filled, mut stays): (HashSet<Join>, HashSet<Value>) = Default::default();
    let mut number: HashMap<Value, Value> = HashMap::default();
    for &s in p.body(b) {
        let (inner, does) = match s {
            Stmt::Let(v) => {
                let d = p.def(v);
                let mut moves = true;
                let mut of = |a: Value| {
                    moves &= !stays.contains(&a);
                    let a = same.of(a);
                    *number.get(&a).unwrap_or(&a)
                };
                let made = match d.op {
                    Op::Join(j) => (!filled.contains(&j)).then_some(Made::Line(d.op, d.args)),
                    Op::Access(a) => {
                        let mut a = *p.access(a);
                        a.each_value_mut(|v| *v = of(*v));
                        a.field = None;
                        still(p, &a, writes).then_some(Made::Read(a))
                    }
                    Op::Undefined => None,
                    op if op.pure() => {
                        let mut args = d.args.map(|a| if a == Value::NONE { a } else { of(a) });
                        if op.info().swaps {
                            args[..2].sort_unstable();
                        }
                        Some(Made::Line(op, args))
                    }
                    _ => None,
                };
                if let Some(made) = made.filter(|_| moves) {
                    let l = Line { made, ty: d.ty, precise: d.precise, v };
                    let alike = |k: &&(Line, Option<Value>)| (&k.0.made, k.0.ty, k.0.precise) == (&l.made, l.ty, l.precise);
                    let twin = with.iter().find(alike).map(|k| k.0.v);
                    if let Some(one) = twin.or_else(|| out.iter().find(alike).map(|k| k.0.v)) {
                        number.insert(v, one);
                    }
                    out.push((l, twin));
                } else {
                    stays.insert(v);
                }
                continue;
            }
            Stmt::Set(j, _) => {
                filled.insert(j);
                continue;
            }
            Stmt::Do(v) if matches!(p.def(v).op, Op::Access(_) | Op::Output(_)) => continue,
            Stmt::If { then, other, .. } => (vec![then, other], vec![Does::of(p, then), Does::of(p, other)]),
            Stmt::Loop { name, body } => (vec![body], vec![Does::of_turns(p, name, body)]),
            // A wait, or a way out.
            _ => break,
        };
        if does.iter().any(|d| d.leaves || d.holds) {
            break;
        }
        for b in inner {
            each_line(p, b, &mut |s| {
                if let Stmt::Set(j, _) = s {
                    filled.insert(j);
                }
            });
        }
    }
    out
}

/// Whether a read finds in front of the question what it finds in an arm.
fn still(p: &Clean, a: &Access, writes: bool) -> bool {
    let Some(on) = a.on else { return false };
    let from_quad = a.sampling().is_some_and(|how| matches!(how.level, Level::Implicit | Level::Bias(_)));
    if a.acts() || from_quad || matches!(a.what, What::Lod { .. }) {
        return false;
    }
    // The number of the descriptor differs, and the arm is where it does not.
    if a.bindings().any(|b| !b.per_lane && b.index.is_some_and(|i| !p.def(i).uniform)) {
        return false;
    }
    match p.resources[on.resource.0 as usize].class {
        Class::Write => !a.coherent && !writes,
        _ => true,
    }
}

/// A read each lane does for itself, of no constant. One for the whole wave
/// costs little, and what it gives would be held for longer.
fn worth(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let Op::Access(a) = d.op else { return false };
    let a = p.access(a);
    let on = a.on.is_some_and(|on| p.resources[on.resource.0 as usize].class != Class::Constants);
    on && !d.uniform && matches!(a.what, What::Load { .. } | What::Sample { .. } | What::Gather { .. })
}

#[cfg(test)]
#[path = "arms_tests.rs"]
mod tests;
