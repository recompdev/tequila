//! Finds the walks of a draft and reads what each was given: which loop, which
//! ray, which flags, where the program's own test of a triangle stands.

use crate::hash::Map as HashMap;
use std::collections::BTreeSet;

use super::super::Refused;
use super::tree::{Tree, Trees};
use super::view::{Base, View};
use super::{NodeTest, Scene};
use crate::clean::{Compare, Join, Op, Value};

const FORCE_OPAQUE: u32 = 1;
const FORCE_OPEN: u32 = 2;
const FIRST: u32 = 4;
const CULL_BACK: u32 = 0x10;
const CULL_FRONT: u32 = 0x20;
/// Both walks pass by leaves that are no triangles.
const SKIP_BOXES: u32 = 0x200;

/// What a join of the walk's loop holds for the program.
#[derive(Debug, Clone)]
pub(super) enum Var {
    /// A number of the nearest hit: `from` a new one, `start` before any.
    Taken { from: Value, start: Option<Value> },
    /// A variable the program's test of a triangle changes: what it is after
    /// the test, in a join of the node where the test ends.
    Own { after: Join, start: Value },
}

/// The program's test of a triangle that is not opaque.
#[derive(Debug, Clone)]
pub(super) struct Test {
    /// Where it starts and the node all its ways end in.
    pub entry: usize,
    pub end: usize,
    pub has: Vec<bool>,
    /// The nearest distance as a join of `end`.
    pub time: Join,
    /// Whether the walk goes on, as a join of `end`, where the test says it by
    /// itself.
    pub goes: Option<Join>,
}

#[derive(Debug, Clone)]
pub(super) struct Walk {
    pub header: usize,
    /// All nodes of the walk, the test's own among them.
    pub has: Vec<bool>,
    pub place: usize,
    /// Node pointers the tests are given: instances first, then triangles.
    pub nodes: [Value; 2],
    pub gives: [Value; 4],
    pub scene: Scene,
    pub ray: [Value; 8],
    pub mask: Mask,
    pub flags: u32,
    pub more: Option<Value>,
    pub limit: Option<Value>,
    pub vars: HashMap<Join, Var>,
    pub test: Option<Test>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mask {
    Known(u32),
    Low(Value),
    /// In the top 8 bits.
    High(Value),
}

pub(super) fn walks(v: &View) -> Result<Vec<Walk>, Refused> {
    let mut tests: Vec<&NodeTest> = v.d.rays.tests.iter().collect();
    tests.sort_by_key(|t| (v.d.graph.rank[t.node], t.place));
    let mut out = vec![];
    let mut k = 0;
    while k < tests.len() {
        let first = tests[k];
        let last = if first.wide { first } else { *tests.get(k + 1).ok_or_else(|| strange(first))? };
        k += if first.wide { 1 } else { 2 };
        out.push(Reader::walk(v, first, last)?);
    }
    Ok(out)
}

fn strange(t: &NodeTest) -> Refused {
    Refused::not_yet(t.place, "a ray walk of a form that is not known")
}

struct Reader<'a> {
    v: &'a View<'a>,
    first: &'a NodeTest,
    last: &'a NodeTest,
    has: &'a [bool],
    header: usize,
    /// The loop that tests triangles.
    inner: usize,
    inside: &'a [bool],
}

impl<'a> Reader<'a> {
    fn walk(v: &'a View<'a>, first: &'a NodeTest, last: &'a NodeTest) -> Result<Walk, Refused> {
        let g = &v.d.graph;
        let outer = g.inner[first.node].ok_or_else(|| strange(first))?;
        let inner = g.inner[last.node].ok_or_else(|| strange(first))?;
        let nests = first.wide || g.loops[inner].outer == Some(outer);
        if first.wide != last.wide || !nests {
            return Err(strange(first));
        }
        let (l, i) = (&g.loops[outer], &g.loops[inner]);
        let r = Reader { v, first, last, has: &l.has, header: l.header, inner: i.header, inside: &i.has };
        r.read()
    }

    /// The node pointer of a test and the start of its structure: a pointer of
    /// two words has both in it.
    fn pointer(&self, t: &NodeTest) -> (Value, Option<Value>) {
        let v = self.v;
        if !t.wide {
            return (t.words[0], Some(t.base[0]));
        }
        let x = v.one(t.words[0]);
        if v.op(x) == Op::IntAdd {
            let &[a, b] = v.args(x) else { return (x, None) };
            for (a, b) in [(a, b), (b, a)] {
                if let Some((base, 5)) = v.with_constant(a, Op::ShiftLeft) {
                    return (b, Some(base));
                }
            }
        }
        (x, None)
    }

    fn no(&self, what: &str) -> Refused {
        Refused::not_yet(self.first.place, format!("a ray walk {what}"))
    }

    /// What `x` may be, down to what stands outside the walk.
    fn all(&self, x: Value, stop: &dyn Fn(Join) -> bool) -> BTreeSet<Value> {
        self.v.sources_in(x, true, Some(self.has), stop)
    }

    fn is_outside(&self, x: Value) -> bool {
        self.v.home(x).is_none_or(|n| !self.has[n])
    }

    fn read(&self) -> Result<Walk, Refused> {
        let v = self.v;
        let k = if self.first.wide { 1 } else { 0 };
        let pointer = |t: &NodeTest| v.plain(self.pointer(t).0);
        let gives = self.last.gives;
        let time = self.time().ok_or_else(|| self.no("without a hit distance"))?;
        let Op::Join(near) = v.op(v.plain(self.last.words[1 + k])) else {
            return Err(self.no("whose reach is no variable"));
        };
        if v.at.get(&near) != Some(&self.inner) {
            return Err(self.no("whose reach is no variable of its loop"));
        }
        let mut trees = Trees::new(v, self.inner, self.inside);
        let taken = trees.turn(near);
        let mut leaves = vec![];
        taken.leaves(&mut leaves);
        let new = |x: Value| self.is_time(x, time);
        if !leaves.iter().flatten().all(|&x| new(x)) || leaves.iter().flatten().next().is_none() {
            return Err(self.no("that takes a hit at another distance"));
        }
        let shape = taken.map(&|x| x.map_or(Tree::Old, |_| Tree::New(Value::NONE)));

        let test = self.test(time)?;
        let mut vars = HashMap::default();
        for &j in v.at.iter().filter(|x| *x.1 == self.inner).map(|x| x.0) {
            let Some(var) = self.var(j, &mut trees, &shape, test.as_ref()) else { continue };
            vars.insert(j, var);
        }
        if !vars.contains_key(&near) {
            return Err(self.no("whose reach is not understood"));
        }

        let scene = self.scene()?;
        let mut ray = [Value::NONE; 8];
        for (n, slot) in [(0, 0), (1, 1), (2, 2), (3, 4), (4, 5), (5, 6)] {
            let all = self.all(self.first.words[2 + k + n], &|_| false);
            let mut own = all.into_iter().filter(|&x| self.is_outside(x));
            ray[slot] = match (own.next(), own.next()) {
                (Some(x), None) => x,
                _ => return Err(self.no("whose ray is not found")),
            };
        }
        ray[3] = self.nearest(time, near, test.as_ref())?;
        ray[7] = match &vars[&near] {
            Var::Taken { start: Some(x), .. } => *x,
            _ => return Err(self.no("whose reach has no start")),
        };
        let (mut flags, more) = self.flags(test.is_some())?;
        let first = self.first_hit(&mut trees, &shape, test.as_ref(), more)?;
        flags |= first;
        Ok(Walk {
            header: self.header,
            has: self.has.to_vec(),
            place: self.first.place,
            nodes: [pointer(self.first), pointer(self.last)],
            gives,
            scene,
            ray,
            mask: self.mask()?,
            flags,
            more,
            limit: self.limit()?,
            vars,
            test,
        })
    }

    /// The distance of the triangle just met: the first number of the test over
    /// the second.
    fn time(&self) -> Option<Value> {
        self.v.lines(self.inside).map(|l| l.1).find(|&x| quotient(self.v, &self.last.gives, x) == Some(0))
    }

    fn is_time(&self, x: Value, time: Value) -> bool {
        self.v.key(self.v.plain(x)) == self.v.key(time)
    }

    /// The program's own test: what runs where the triangle is not opaque.
    fn test(&self, time: Value) -> Result<Option<Test>, Refused> {
        let v = self.v;
        let g = &v.d.graph;
        let splits = g.order.iter().copied().filter(|&n| self.inside[n]);
        let Some((entry, opaque)) = splits.into_iter().find_map(|n| {
            let (when, yes, no) = v.split(n)?;
            self.opaque(when).map(|is| if is { (no, yes) } else { (yes, no) })
        }) else {
            return Ok(None);
        };
        let ends = |n: usize| !self.inside[n] || n == self.inner;
        let reach = |from: usize, without: Option<usize>| {
            let mut seen = vec![false; v.d.nodes.len()];
            let mut open = vec![from];
            while let Some(n) = open.pop() {
                if ends(n) || Some(n) == without || std::mem::replace(&mut seen[n], true) {
                    continue;
                }
                open.extend(&g.after[n]);
            }
            seen
        };
        let (a, b) = (reach(entry, None), reach(opaque, None));
        let leaves = |has: &[bool], end: usize| {
            let from = g.order.iter().copied().filter(|&n| has[n]);
            from.flat_map(|n| &g.after[n]).any(|&t| !has[t] && t != end)
        };
        let both = g.order.iter().copied().filter(|&n| a[n] && b[n]);
        let found = both.map(|n| (n, reach(entry, Some(n)))).find(|(n, has)| !leaves(has, *n));
        let Some((end, has)) = found else { return Err(self.no("whose own test has more than one end")) };
        if !has[entry] {
            return Ok(None);
        }
        if g.before[entry].len() != 1 {
            return Err(self.no("whose own test has more than one way in"));
        }
        let mut near = None;
        for &j in v.at.iter().filter(|x| *x.1 == end).map(|x| x.0) {
            let sets = v.sets.get(&j).map_or(&[][..], |s| s);
            let opaque = sets.iter().filter(|s| !has[s.0]).any(|s| self.is_time(self.path(s.2, opaque), time));
            let own = sets.iter().filter(|s| has[s.0]);
            if opaque || own.flat_map(|s| self.all(s.2, &|_| false)).any(|x| self.is_time(x, time)) {
                near = near.or(Some((j, opaque))).filter(|n| n.1 >= opaque).or(Some((j, opaque)));
            }
        }
        let time = near.ok_or_else(|| self.no("whose own test never takes a hit"))?.0;
        let goes = v.at.iter().filter(|x| *x.1 == end).map(|x| *x.0).find(|&j| self.goes(j));
        Ok(Some(Test { entry, end, has, time, goes }))
    }

    /// `x` where the way came straight through the opaque arm.
    fn path(&self, x: Value, _from: usize) -> Value {
        self.v.one(x)
    }

    /// Whether `when` asks if the triangle is opaque: `true` for yes, `false`
    /// for its opposite.
    fn opaque(&self, when: Value) -> Option<bool> {
        let v = self.v;
        let when = v.one(when);
        if v.op(when) == Op::BoolNot {
            return self.opaque(v.args(when)[0]).map(|b| !b);
        }
        let (how, a, b) = v.compare(when)?;
        let x = if v.known(a) == Some(1) { b } else { a };
        if v.known(a) != Some(1) && v.known(b) != Some(1) || v.op(x) != Op::Or {
            return None;
        }
        let &[a, b] = v.args(x) else { return None };
        let forced = |x: Value| matches!(*v.args(x), [_, at, n] if v.op(x) == Op::UnsignedField && v.known(at) == Some(4) && v.known(n) == Some(2));
        let own = |x: Value| v.with_constant(x, Op::And).is_some_and(|x| x.1 == 1);
        if !(forced(a) && own(b) || forced(b) && own(a)) {
            return None;
        }
        match how {
            Compare::IntEq => Some(true),
            Compare::IntNe => Some(false),
            _ => None,
        }
    }

    /// What `j` of the inner header is to the program.
    fn var(&self, j: Join, trees: &mut Trees, shape: &Tree, test: Option<&Test>) -> Option<Var> {
        let v = self.v;
        let sets = v.sets.get(&j)?;
        let t = trees.turn(j);
        let mut leaves = vec![];
        t.leaves(&mut leaves);
        let new: BTreeSet<Value> = leaves.iter().flatten().copied().collect();
        let own = |x: Value| v.op(x) == Op::Join(j);
        let made = |k: Join| new.iter().any(|&x| v.op(x) == Op::Join(k));
        let entry: BTreeSet<Value> = sets
            .iter()
            .filter(|s| !self.inside[s.0])
            .flat_map(|s| self.all(s.2, &|k| k == j || made(k)))
            .collect();
        if new.len() == 1 && t.map(&|x| x.map_or(Tree::Old, |_| Tree::New(Value::NONE))) == *shape {
            let from = *new.first()?;
            let mut start = entry.into_iter().filter(|&x| !own(x) && v.key(x) != v.key(from) && self.is_outside(x));
            let start = match (start.next(), start.next()) {
                (Some(x), None) => Some(x),
                _ => None,
            };
            return Some(Var::Taken { from, start });
        }
        let test = test?;
        let ways = t.only_at(test.end)?;
        if ways.iter().any(|w| !test.has[w.0] && w.1 != Tree::Old) {
            return None;
        }
        // The join of the test's end that goes into this one.
        let ends: Vec<Join> = v.at.iter().filter(|x| *x.1 == test.end).map(|x| *x.0).collect();
        let back = sets.iter().filter(|s| self.inside[s.0]);
        let to: BTreeSet<Join> = back
            .flat_map(|s| v.sources(s.2, false, &|k| k == j || ends.contains(&k)))
            .filter_map(|x| if let Op::Join(k) = v.op(x) { Some(k).filter(|k| ends.contains(k)) } else { None })
            .collect();
        let mut start = entry.into_iter().filter(|&x| !own(x) && self.is_outside(x));
        match (start.next(), start.next(), to.len()) {
            (Some(start), None, 1) => Some(Var::Own { after: *to.first()?, start }),
            _ => None,
        }
    }

    fn scene(&self) -> Result<Scene, Refused> {
        let v = self.v;
        let mut found: Vec<Value> = vec![];
        let base = self.pointer(self.first).1.ok_or_else(|| self.no("through a structure that is not found"))?;
        for x in self.all(base, &|_| false) {
            found.extend(v.scene(x));
        }
        found.sort_unstable();
        found.dedup();
        match found[..] {
            [x] => Ok(v.d.rays.words[&x].clone()),
            _ => Err(self.no("through a structure that is not found")),
        }
    }

    /// Joins that say whether the walk goes on: 3 is yes.
    fn goes(&self, j: Join) -> bool {
        self.asked().iter().any(|&x| {
            let all = self.v.sources(x, false, &|k| k == j);
            all.iter().any(|&x| self.v.op(x) == Op::Join(j))
        })
    }

    fn asked(&self) -> Vec<Value> {
        let v = self.v;
        let g = &v.d.graph;
        let mut out = vec![];
        for n in g.order.iter().copied().filter(|&n| self.inside[n]) {
            let mut open: Vec<Value> = v.split(n).map(|s| s.0).into_iter().collect();
            while let Some(x) = open.pop() {
                match v.op(x) {
                    Op::BoolNot | Op::BoolAnd | Op::BoolOr => open.extend(v.args(x)),
                    Op::Compare(Compare::IntEq | Compare::IntNe) => {
                        let &[a, b] = v.args(x) else { continue };
                        out.extend([(a, b), (b, a)].into_iter().filter(|x| v.known(x.0) == Some(3)).map(|x| x.1));
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// Whether the walk ends with the first hit it takes, as a flag.
    fn first_hit(&self, trees: &mut Trees, shape: &Tree, _test: Option<&Test>, more: Option<Value>) -> Result<u32, Refused> {
        let v = self.v;
        let heart = shape.heart();
        for x in self.asked() {
            let t = trees.tree(x, None);
            let Some(t) = t.part(heart) else { continue };
            let Some(first) = self.at_opaque(t, heart) else { continue };
            return match first {
                Tree::New(x) if v.known(x) == Some(3) => Ok(0),
                Tree::New(x) if v.known(x) == Some(0) => Ok(FIRST),
                Tree::Choice(..) if more.is_some() => Ok(0),
                _ => Err(self.no("that ends in a way that is not known")),
            };
        }
        Ok(0)
    }

    /// The leaf of `t` that stands where `like` takes the hit without a
    /// question of the program.
    fn at_opaque(&self, t: &Tree, like: &Tree) -> Option<Tree> {
        match (t, like) {
            (t, Tree::New(_)) => Some(t.clone()),
            (Tree::Choice(_, a, b), Tree::Choice(_, c, d)) => self.at_opaque(a, c).or_else(|| self.at_opaque(b, d)),
            (Tree::Ways(_, a), Tree::Ways(_, b)) => {
                let pairs = b.iter().filter_map(|(p, l)| a.iter().find(|x| x.0 == *p).map(|x| (&x.1, l)));
                let mut pairs: Vec<_> = pairs.collect();
                pairs.sort_by_key(|x| !matches!(x.1, Tree::New(_)));
                pairs.into_iter().find_map(|(t, l)| self.at_opaque(t, l))
            }
            (t, Tree::Choice(_, a, b)) => self.at_opaque(t, a).or_else(|| self.at_opaque(t, b)),
            (t @ Tree::New(_), Tree::Ways(..)) => Some(t.clone()),
            _ => None,
        }
    }

    /// The other side of the compare that wants the distance not below it.
    fn nearest(&self, time: Value, near: Join, test: Option<&Test>) -> Result<Value, Refused> {
        let v = self.v;
        let mut found: Vec<Value> = vec![];
        for (n, x) in v.lines(self.inside) {
            if test.is_some_and(|t| t.has[n]) {
                continue;
            }
            let Some((how, a, b)) = v.compare(x) else { continue };
            let other = match how {
                Compare::FloatLe | Compare::FloatLt if self.is_time(b, time) => a,
                Compare::FloatLt | Compare::FloatLe if self.is_time(a, time) => b,
                _ => continue,
            };
            let own = self.all(other, &|j| j == near);
            if own.iter().any(|&x| v.op(x) == Op::Join(near)) {
                continue;
            }
            let own: Vec<Value> = own.into_iter().filter(|&x| self.is_outside(x)).collect();
            if let [x] = own[..]
                && !found.iter().any(|&f| v.key(f) == v.key(x))
            {
                found.push(x);
            }
        }
        match found[..] {
            [x] => Ok(x),
            _ => Err(self.no("whose nearest distance is not found")),
        }
    }

    /// The instance's word 48, where `x` is one.
    fn instance_word(&self, x: Value, at: i32) -> bool {
        self.all(x, &|_| false).iter().any(|x| {
            let Some(raw) = self.v.d.rays.raw.get(x) else { return false };
            let Some(p) = self.v.place(raw.low) else { return false };
            p.node.is_some() && matches!(p.base, Base::Scene(_) | Base::Either) && p.at as i32 + raw.at == at
        })
    }

    /// The instance mask: the top byte of the instance's word against it.
    fn mask(&self) -> Result<Mask, Refused> {
        let mut found: Vec<Mask> = vec![];
        for (_, x) in self.v.lines(self.has) {
            if let Some(m) = self.masked(x)?
                && !found.contains(&m)
            {
                found.push(m);
            }
        }
        match found[..] {
            [m] => Ok(m),
            [] => Err(self.no("without an instance mask")),
            _ => Err(self.no("with more than one instance mask")),
        }
    }

    /// The mask `x` asks for, if it asks.
    fn masked(&self, x: Value) -> Result<Option<Mask>, Refused> {
        let v = self.v;
        let &[a, b] = v.args(x) else { return Ok(None) };
        let word = |x: Value| self.instance_word(x, 48);
        let top = |x: Value| v.with_constant(x, Op::ShiftRight).filter(|w| w.1 >= 24 && word(w.0)).map(|w| w.1 - 24);
        match v.op(x) {
            // Some bits alone are moved down first, one against a number that is
            // 1 or 0 for something else asked.
            Op::And => {
                let bit = |x: Value| {
                    let x = v.one(x);
                    let ends = matches!(*v.args(x), [_, p, q] if matches!((v.known(p), v.known(q)), (Some(1), Some(0)) | (Some(0), Some(1))));
                    v.op(x) == Op::Select && ends
                };
                for (a, b) in [(a, b), (b, a)] {
                    if let Some(by) = top(a) {
                        let k = v.known(b).filter(|&k| k << by <= 0xFF).or(bit(b).then_some(1));
                        return Ok(k.map(|k| Mask::Known(k << by)));
                    }
                    if !word(a) {
                        continue;
                    }
                    if let Some(k) = v.known(b) {
                        return Ok((k & 0xFF_FFFF == 0).then_some(Mask::Known(k >> 24)));
                    }
                    if v.d.rays.masks.contains_key(&v.plain(b)) {
                        return Ok(None);
                    }
                    let own: Vec<Value> = self.all(b, &|_| false).into_iter().collect();
                    let [m] = own[..] else { return Err(self.no("whose instance mask is not found")) };
                    return Ok(Some(match v.with_constant(m, Op::ShiftLeft) {
                        Some((m, 24)) => Mask::Low(m),
                        _ => Mask::High(m),
                    }));
                }
                Ok(None)
            }
            // The word is above what its low bits can be: one of the top ones.
            Op::Compare(Compare::UnsignedLt) if word(b) => {
                let low = v.known(a).filter(|k| (k & (k + 1)) == 0 && *k >= 0xFF_FFFF);
                Ok(low.map(|k| Mask::Known(0xFF & !(k >> 24))))
            }
            Op::Compare(Compare::SignedLt) if word(a) && v.known(b) == Some(0) || word(b) && v.known(a) == Some(u32::MAX) => {
                Ok(Some(Mask::Known(0x80)))
            }
            _ => Ok(None),
        }
    }

    /// The flags the walk was made for, and those it is given as a number.
    fn flags(&self, tests: bool) -> Result<(u32, Option<Value>), Refused> {
        let v = self.v;
        let (mut flags, mut more) = (SKIP_BOXES, None);
        // One of these follows the instance's own flags: its winding times what
        // is asked for.
        let winding = |x: Value| {
            let &[a, b] = v.args(x) else { return false };
            let sign = |x: Value| {
                let &[w, at, n] = v.args(v.one(x)) else { return false };
                v.op(v.one(x)) == Op::SignedField && v.known(at) == Some(0) && v.known(n) == Some(2) && self.winding_word(w)
            };
            v.op(x) == Op::SignedMul24 && (sign(a) || sign(b))
        };
        let mut culls = vec![];
        for (_, x) in v.lines(self.has) {
            let &[a, b] = v.args(x) else { continue };
            if v.op(x) == Op::SignedMul24 {
                let (a, b) = (v.one(a), v.one(b));
                culls.extend(if winding(a) { Some(b) } else { winding(b).then_some(a) });
            }
        }
        culls.sort_unstable();
        culls.dedup();
        let &[cull] = &culls[..] else { return Err(self.no("that culls in a way that is not known")) };
        match v.known(cull) {
            Some(0) => {}
            Some(1) => flags |= CULL_BACK,
            Some(u32::MAX) => flags |= CULL_FRONT,
            Some(_) => return Err(self.no("that culls in a way that is not known")),
            None => more = Some(self.runtime(cull).ok_or_else(|| self.no("with flags that are not found"))?),
        }
        // Beside it stands what the instance, or the walk, says of opacity.
        for (_, x) in v.lines(self.has) {
            if v.op(x) != Op::Or {
                continue;
            }
            let &[a, b] = v.args(x) else { continue };
            let turned = |x: Value| {
                v.with_constant(x, Op::And).is_some_and(|x| {
                    x.1 == 3 && matches!(*v.args(v.one(x.0)), [p, q] if winding(v.one(p)) || winding(v.one(q)))
                })
            };
            let other = if turned(a) { b } else if turned(b) { a } else { continue };
            match v.known(other) {
                Some(4) => flags |= FORCE_OPAQUE,
                Some(8) => flags |= FORCE_OPEN,
                _ => {}
            }
        }
        // A walk that never asks takes every triangle.
        if !tests {
            flags = flags & !FORCE_OPEN | FORCE_OPAQUE;
        }
        Ok((flags, more))
    }

    /// The instance's flags with the winding's bit turned.
    fn winding_word(&self, x: Value) -> bool {
        let v = self.v;
        v.with_constant(x, Op::Xor).filter(|x| x.1 == 1).is_some_and(|x| {
            let top = v.one(x.0);
            match (v.op(top), v.args(top)) {
                (Op::ShiftRight, &[w, at]) => v.known(at) == Some(24) && self.instance_word(v.one(w), 52),
                (Op::UnsignedField, &[w, at, n]) => {
                    (v.known(at), v.known(n)) == (Some(24), Some(8)) && self.instance_word(v.one(w), 52)
                }
                _ => false,
            }
        })
    }

    /// The word of flags that `max(-1, its bits 4 and 5, signed)` is made of.
    fn runtime(&self, cull: Value) -> Option<Value> {
        let v = self.v;
        let (field, k) = v.with_constant(cull, Op::SignedMax)?;
        let field = v.one(field);
        let &[f, at, n] = v.args(field) else { return None };
        let fits = v.op(field) == Op::SignedField && v.known(at) == Some(4) && v.known(n) == Some(2) && k == u32::MAX;
        fits.then(|| v.one(f)).filter(|&f| self.is_outside(f))
    }

    /// The number of steps the walk stops at, where it is no constant.
    fn limit(&self) -> Result<Option<Value>, Refused> {
        let v = self.v;
        let mut found: Vec<Value> = vec![];
        for (_, x) in v.lines(self.has) {
            let Some((_, a, b)) = v.compare(x) else { continue };
            let other = if self.v.counts(a) { b } else if self.v.counts(b) { a } else { continue };
            if v.known(other).is_none() && !v.counts(other) {
                found.push(v.one(other));
            }
        }
        found.sort_unstable();
        found.dedup();
        match found[..] {
            [] => Ok(None),
            [x] if self.is_outside(x) => Ok(Some(x)),
            _ => Err(self.no("with a limit that is not found")),
        }
    }
}

/// 0, 2 or 3 where `x` is that number of a test over its second.
pub(super) fn quotient(v: &View, gives: &[Value; 4], x: Value) -> Option<usize> {
    if !matches!(v.op(x), Op::FloatMul | Op::FloatMulZero) {
        return None;
    }
    let &[a, b] = v.args(x) else { return None };
    let under = |x: Value| over(v, gives, x);
    let which = |x: Value| gives.iter().position(|&g| g == v.plain(x)).filter(|&k| k != 1);
    if under(a) { which(b) } else { under(b).then(|| which(a)).flatten() }
}

/// One over the second number of a test.
pub(super) fn over(v: &View, gives: &[Value; 4], x: Value) -> bool {
    let x = v.plain(x);
    v.op(x) == Op::Reciprocal && v.plain(v.args(x)[0]) == gives[1]
}
