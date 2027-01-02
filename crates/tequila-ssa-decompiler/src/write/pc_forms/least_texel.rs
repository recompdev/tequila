//! A gather at a named level of which only the least texel counts, as a test
//! against the farthest depth asks for it: a minimum filter gives it in one
//! read where the four texels are four. The lines that take the texels apart
//! and together again go, and the last minimum is of the read.
//!
//! A gather has its four texels whatever their weights are, and a minimum
//! filter leaves out those of weight 0. So the program's own place is never
//! sampled: from the corner the gather has, it is the edge between two texels
//! where both count, half the weight each, and the middle of the one that does
//! where the program drops the other. A weight that counts is far from 0, and
//! an error of the place can add a texel, never lose one.

use crate::clean::{AccessId, Clean, Filter, Fold, Level, Op, Sampler, Stmt, Value, What, each_line};
use crate::functions::Readers;
use crate::hash::{Map as HashMap, Set as HashSet};
use std::hash::Hash;

/// The least texel of a gather, for the line of the last minimum.
#[derive(Debug)]
pub(super) struct Least {
    pub gather: Value,
    /// Across and down: whether the second texel counts. `None`: always.
    pub counts: [Option<Value>; 2],
    /// What else the minimum is of.
    pub others: Vec<Value>,
}

#[derive(Default)]
pub(super) struct Found {
    /// By the last minimum.
    pub ends: HashMap<Value, Least>,
    /// The lines between, and the gathers.
    pub gone: HashSet<Value>,
}

/// Where a line is: its body, and how many are before it there.
pub(super) type Spot = (usize, usize);

/// For each group of least texels with one `key` the last line in front of all
/// of them: what they share is made there once, also where each is in an arm of
/// its own. Every operand they have in common is known there.
pub(super) fn fronts<K: Eq + Hash>(p: &Clean, found: &Found, key: impl Fn(&Least) -> K) -> Vec<(Spot, Vec<Value>)> {
    let mut over: Vec<Option<Spot>> = vec![None; p.bodies.len()];
    let mut ends: Vec<(Value, Spot)> = Vec::new();
    for (b, lines) in p.bodies.iter().enumerate() {
        for (n, s) in lines.iter().enumerate() {
            match *s {
                Stmt::If { then, other, .. } => [then, other].iter().for_each(|inner| over[inner.0 as usize] = Some((b, n))),
                Stmt::Loop { body, .. } => over[body.0 as usize] = Some((b, n)),
                Stmt::Let(v) if found.ends.contains_key(&v) => ends.push((v, (b, n))),
                _ => {}
            }
        }
    }
    // The line and those it is inside of, the outermost first.
    let way = |spot: Spot| {
        let mut all: Vec<Spot> = std::iter::successors(Some(spot), |s| over[s.0]).collect();
        all.reverse();
        all
    };
    let mut groups: HashMap<K, usize> = HashMap::default();
    let mut fronts: Vec<(Vec<Spot>, Vec<Value>)> = Vec::new();
    for (v, spot) in ends {
        let own = way(spot);
        let n = *groups.entry(key(&found.ends[&v])).or_insert_with(|| {
            fronts.push((own.clone(), Vec::new()));
            fronts.len() - 1
        });
        let (all, of) = &mut fronts[n];
        of.push(v);
        // As far as both are in the same bodies; of two lines there the first.
        let same = all.iter().zip(&own).take_while(|(a, b)| a.0 == b.0).count();
        all.truncate(same);
        let last = all.last_mut().expect("both are in the main body");
        last.1 = last.1.min(own[same - 1].1);
    }
    fronts.into_iter().map(|(way, of)| (*way.last().expect("a line"), of)).collect()
}

/// The title's sampler `s`, for the least texel. Level, edges and border stay.
/// `None` where a named level is not one level of the texture for it.
pub(super) fn sampler(s: &Sampler) -> Option<Sampler> {
    let whole = |lod: u16| lod.is_multiple_of(256);
    (whole(s.least_lod) && whole(s.most_lod)).then_some(Sampler {
        min: Filter::Linear,
        mag: Filter::Linear,
        mip: Filter::Point,
        anisotropy: 1,
        fold: Fold::Minimum,
        rounds: false,
        ..*s
    })
}

/// Looks for the gathers that `fits` takes.
pub(super) fn find(p: &Clean, fits: impl Fn(Value) -> bool) -> Found {
    let mut found = Found::default();
    let at_a_level = |a: AccessId| matches!(p.access(a).what, What::Gather { how, .. } if matches!(how.level, Level::Exact(_)));
    if !p.values.iter().any(|d| matches!(d.op, Op::Access(a) if at_a_level(a))) {
        return found;
    }
    let mut body = vec![usize::MAX; p.values.len()];
    for (n, lines) in p.bodies.iter().enumerate() {
        for s in lines {
            if let Stmt::Let(v) = *s {
                body[v.0 as usize] = n;
            }
        }
    }
    let tree = Tree { p, readers: Readers::new(p), body };
    each_line(p, p.main, &mut |s| {
        let Stmt::Let(v) = s else { return };
        if matches!(p.def(v).op, Op::Access(a) if at_a_level(a))
            && fits(v)
            && let Some((end, least, gone)) = tree.least(v)
        {
            // Two gathers in one tree: the first has it.
            let taken = |v: &Value| found.gone.contains(v) || found.ends.contains_key(v);
            if !taken(&end) && !gone.iter().any(taken) {
                found.ends.insert(end, least);
                found.gone.extend(gone);
            }
        }
    });
    found
}

struct Tree<'p> {
    p: &'p Clean,
    readers: Readers,
    /// The body of each line's value.
    body: Vec<usize>,
}

/// A texel on its way to the minimum: the last line it is alone in, the
/// questions it counts by, and what is there where it does not count.
struct Texel {
    at: Value,
    counts: Vec<Value>,
    instead: Option<Value>,
}

impl Tree<'_> {
    /// The one line that reads `v`, in the body of `v`.
    fn reader(&self, v: Value) -> Option<Value> {
        let &[one] = self.readers.of(v)? else { return None };
        (self.body[v.0 as usize] == self.body[one.0 as usize]).then_some(one)
    }

    /// `a` and `b`: both the same value, or the same constant.
    fn same(&self, a: Value, b: Value) -> bool {
        a == b || self.p.constant(a).is_some_and(|x| self.p.constant(b) == Some(x)) && self.p.ty(a) == self.p.ty(b)
    }

    /// The questions that all have to be so for `v` to be.
    fn questions(&self, v: Value, to: &mut Vec<Value>) {
        let d = self.p.def(v);
        if d.op == Op::BoolAnd {
            d.args[..2].iter().for_each(|&a| self.questions(a, to));
        } else if !to.contains(&v) {
            to.push(v);
        }
    }

    /// Follows a part of the gather through the choices that may drop it.
    fn texel(&self, part: Value, gone: &mut Vec<Value>) -> Option<Texel> {
        let mut texel = Texel { at: part, counts: Vec::new(), instead: None };
        loop {
            gone.push(texel.at);
            let next = self.reader(texel.at)?;
            let d = self.p.def(next);
            match d.op {
                Op::FloatMin => return Some(texel),
                Op::Select if d.args[1] == texel.at && d.args[2] != texel.at => {
                    if texel.instead.is_some_and(|had| !self.same(had, d.args[2])) {
                        return None;
                    }
                    self.questions(d.args[0], &mut texel.counts);
                    texel.instead = Some(d.args[2]);
                    texel.at = next;
                }
                _ => return None,
            }
        }
    }

    /// The minima over `v`, each the only reader of the one before.
    fn above(&self, mut v: Value) -> Vec<Value> {
        let mut all = Vec::new();
        while let Some(next) = self.reader(v).filter(|&n| self.p.def(n).op == Op::FloatMin) {
            all.push(next);
            v = next;
        }
        all
    }

    /// The last minimum, what it is of, and the lines it makes useless.
    fn least(&self, gather: Value) -> Option<(Value, Least, Vec<Value>)> {
        let mut gone = vec![gather];
        let mut texels: [Option<Texel>; 4] = [const { None }; 4];
        let parts = self.readers.of(gather)?;
        for &part in parts {
            let Op::Part(k) = self.p.def(part).op else { return None };
            if self.body[part.0 as usize] != self.body[gather.0 as usize] || texels[k as usize].is_some() {
                return None;
            }
            texels[k as usize] = Some(self.texel(part, &mut gone)?);
        }
        // From the lower left against the clock: the first texel is the last.
        let [Some(below), Some(both), Some(beside), Some(first)] = texels else { return None };
        if !first.counts.is_empty() || beside.counts.len() > 1 || below.counts.len() > 1 {
            return None;
        }
        let mut each = beside.counts.clone();
        each.extend(below.counts.iter().filter(|q| !beside.counts.contains(q)));
        if each.len() != both.counts.len() || !each.iter().all(|q| both.counts.contains(q)) {
            return None;
        }
        let counts = [&beside, &below].map(|t| t.counts.first().copied());
        let texels = [below, both, beside, first];
        let instead: Vec<Value> = texels.iter().filter_map(|t| t.instead).collect();
        let above = [0, 1, 2, 3].map(|k| self.above(texels[k].at));
        // Of the minima over all four, the first that is also of what stands in
        // place of a texel that does not count.
        for &end in &above[0] {
            if !above[1..].iter().all(|a| a.contains(&end)) {
                continue;
            }
            let mut inside: Vec<Value> = Vec::new();
            for all in &above {
                inside.extend(all.iter().take_while(|&&v| v != end));
            }
            let own = |v: &Value| inside.contains(v) || texels.iter().any(|t| t.at == *v);
            let mut others: Vec<Value> = Vec::new();
            for &v in inside.iter().chain([&end]) {
                for &a in self.p.def(v).args[..2].iter().filter(|a| !own(a)) {
                    if !others.iter().any(|&o| self.same(o, a)) {
                        others.push(a);
                    }
                }
            }
            if instead.iter().all(|&i| others.iter().any(|&o| self.same(o, i))) {
                gone.extend(inside);
                return Some((end, Least { gather, counts, others }, gone));
            }
        }
        None
    }
}

#[cfg(test)]
#[path = "least_texel_tests.rs"]
mod tests;
