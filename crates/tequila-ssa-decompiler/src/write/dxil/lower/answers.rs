//! Questions about one small number, one inside the other, where every answer
//! is a constant.
//!
//! That is an array of constants the author looked up, or a `switch` over the
//! kind of a material. Where lanes hold different numbers the card goes through
//! all questions down to the deepest one, saves which lanes are in for each and
//! puts them back on the way out. The answer is a function of the number alone,
//! so here each bit of it is a word with one bit for each number, shifted down
//! by the number: no branch, no mask and no read of memory. The driver leaves
//! out the bits nobody asks for.

use crate::clean::{Body, Clean, Compare, Join, Op, Scalar, Stmt, Ty, Value};
use crate::edit::{Edit, each_line};
use crate::range::top;
use crate::write::dxil::Options;
use crate::hash::Map as HashMap;
use std::collections::BTreeMap;

/// Fewer questions cost less than the words.
const LEAST: usize = 6;

pub(super) fn run(p: &mut Clean, _: &Options) -> bool {
    let mut found = HashMap::default();
    find(p, p.main, &mut found);
    each_line(p, |e, line| {
        let Stmt::If { then, .. } = *line else { return false };
        let Some(answers) = found.get(&then) else { return false };
        for (j, all) in &answers.of {
            let v = write(e, answers.index, all);
            e.line(Stmt::Set(*j, v));
        }
        e.drop_line();
        true
    })
}

/// The questions in `b` that go, by the arm of each, the outermost ones first.
fn find(p: &Clean, b: Body, found: &mut HashMap<Body, Answers>) {
    for (n, s) in p.body(b).iter().enumerate() {
        match *s {
            Stmt::If { when, then, other } => {
                if let Some(answers) = Answers::of(p, &p.body(b)[..n], when, [then, other]) {
                    found.insert(then, answers);
                } else {
                    find(p, then, found);
                    find(p, other, found);
                }
            }
            Stmt::Loop { body, .. } => find(p, body, found),
            _ => {}
        }
    }
}

/// What `j` was given last by the lines in front.
fn held(before: &[Stmt], j: Join) -> Option<Value> {
    for s in before.iter().rev() {
        match *s {
            Stmt::Set(k, v) if k == j => return Some(v),
            Stmt::If { .. } | Stmt::Loop { .. } => return None,
            _ => {}
        }
    }
    None
}

struct Answers {
    index: Value,
    /// What each join holds in the end, for 0, 1, 2 and so on.
    of: BTreeMap<Join, Vec<u32>>,
}

impl Answers {
    fn of(p: &Clean, before: &[Stmt], when: Value, arms: [Body; 2]) -> Option<Self> {
        let index = asked(p, when)?;
        let top = top(p, index);
        if p.def(index).uniform || top >= u32::BITS {
            return None;
        }
        let questions = 1 + arms.iter().map(|&b| questions(p, b)).sum::<Option<usize>>()?;
        if questions < LEAST {
            return None;
        }
        let one = |k| One { p, index, k };
        let mut of: BTreeMap<Join, Vec<Option<u32>>> = BTreeMap::new();
        for k in 0..=top {
            let (one, mut sets) = (one(k), BTreeMap::new());
            one.body(arms[usize::from(one.value(when, DEEP)? == 0)], &mut sets)?;
            for (j, v) in sets {
                of.entry(j).or_insert_with(|| vec![None; top as usize + 1])[k as usize] = Some(v);
            }
        }
        // Not set by the questions: what it held in front of them.
        let of = of.into_iter().map(|(j, all)| {
            let all = (0..).zip(all).map(|(k, x)| x.or_else(|| one(k).value(held(before, j)?, DEEP)));
            Some((j, all.collect::<Option<Vec<u32>>>()?))
        });
        let of: BTreeMap<Join, Vec<u32>> = of.collect::<Option<_>>()?;
        let whole = of.keys().all(|j| p.joins[j.0 as usize] == Ty::U32);
        let bits: u32 = of.values().map(|all| differ(all).count_ones()).sum();
        (whole && bits as usize <= questions).then_some(Answers { index, of })
    }
}

/// The element of `all` at the index.
fn write(e: &mut Edit, index: Value, all: &[u32]) -> Value {
    let mut sum = None;
    let differ = differ(all);
    for bit in (0..u32::BITS).filter(|bit| differ >> bit & 1 != 0) {
        let word = (0..).zip(all).fold(0, |word, (k, x)| word | (x >> bit & 1) << k);
        let [word, one, by] = [word, 1, bit].map(|k| e.constant(Scalar::U32, k));
        let mut v = e.make(Op::ShiftRight, Ty::U32, &[word, index], index);
        v = e.make(Op::And, Ty::U32, &[v, one], index);
        if bit != 0 {
            v = e.make(Op::ShiftLeft, Ty::U32, &[v, by], index);
        }
        sum = Some(sum.map_or(v, |sum| e.make(Op::Or, Ty::U32, &[sum, v], index)));
    }
    let always = all.iter().fold(u32::MAX, |a, b| a & b);
    let always = (always != 0 || sum.is_none()).then(|| e.constant(Scalar::U32, always));
    match (sum, always) {
        (Some(sum), Some(k)) => e.make(Op::Or, Ty::U32, &[sum, k], index),
        (sum, k) => sum.or(k).expect("one of the two"),
    }
}

/// The bits that are not the same in all of them.
fn differ(all: &[u32]) -> u32 {
    all.iter().fold(0, |bits, x| bits | (x ^ all[0]))
}

/// The number that `when` compares with a constant.
fn asked(p: &Clean, when: Value) -> Option<Value> {
    let d = p.def(when);
    match d.op {
        Op::BoolNot => asked(p, d.args[0]),
        Op::Compare(Compare::IntEq | Compare::IntNe) => {
            let [a, b, ..] = d.args;
            [(a, b), (b, a)].into_iter().find(|&(_, k)| p.constant(k).is_some()).map(|(x, _)| x)
        }
        _ => None,
    }
}

/// How many questions are in `b`, if it does nothing else than fill joins.
fn questions(p: &Clean, b: Body) -> Option<usize> {
    p.body(b).iter().try_fold(0, |n, s| match *s {
        Stmt::Let(v) => p.def(v).op.pure().then_some(n),
        Stmt::Set(..) => Some(n),
        Stmt::If { then, other, .. } => Some(n + 1 + questions(p, then)? + questions(p, other)?),
        _ => None,
    })
}

/// How many operations in a row are followed back.
const DEEP: u32 = 8;

/// The program where the index is `k`.
struct One<'a> {
    p: &'a Clean,
    index: Value,
    k: u32,
}

impl One<'_> {
    fn body(&self, b: Body, sets: &mut BTreeMap<Join, u32>) -> Option<()> {
        for s in self.p.body(b) {
            match *s {
                Stmt::Set(j, v) => {
                    sets.insert(j, self.value(v, DEEP)?);
                }
                Stmt::If { when, then, other } => {
                    let arm = if self.value(when, DEEP)? != 0 { then } else { other };
                    self.body(arm, sets)?;
                }
                _ => {}
            }
        }
        Some(())
    }

    /// `v`, where it hangs on nothing but the index.
    fn value(&self, v: Value, deep: u32) -> Option<u32> {
        if v == self.index {
            return Some(self.k);
        }
        let d = self.p.def(v);
        if let Op::Constant(k) = d.op {
            return Some(k);
        }
        let of = |n: usize| self.value(d.args[n], deep.checked_sub(1)?);
        Some(match d.op {
            Op::Compare(Compare::IntEq) => (of(0)? == of(1)?).into(),
            Op::Compare(Compare::IntNe) => (of(0)? != of(1)?).into(),
            Op::BoolNot => (of(0)? == 0).into(),
            Op::BoolAnd => (of(0)? != 0 && of(1)? != 0).into(),
            Op::BoolOr => (of(0)? != 0 || of(1)? != 0).into(),
            Op::Select => of(if of(0)? != 0 { 1 } else { 2 })?,
            _ => return None,
        })
    }
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
