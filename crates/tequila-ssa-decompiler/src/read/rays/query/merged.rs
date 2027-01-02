//! Numbers of a hit that one of several walks took: each way stores what its
//! own walk answers, and the read behind takes that.

use super::super::view::Place;
use super::*;

/// Where a word of a hit's node is read, while its registers may still hold
/// what one walk or another left there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct State {
    /// The pointer to the triangle, for a word of it.
    leaf: Option<Value>,
    /// The word that holds where the triangle's structure starts.
    part: Option<Value>,
    /// The pointer to the instance, and the word with the scene's start.
    instance: Option<Value>,
    scene: Option<Value>,
    /// Where the instance's node starts, while that is one address or another.
    start: Option<Value>,
}

/// A way that still needs its own answer.
#[derive(Debug, Clone, Copy)]
pub(super) struct Way {
    from: usize,
    to: usize,
    into: Join,
    state: State,
    hit: Hit,
}

impl State {
    fn all(self) -> [Option<Value>; 5] {
        [self.leaf, self.part, self.instance, self.scene, self.start]
    }

    fn map(self, mut f: impl FnMut(Value) -> Value) -> Self {
        let [leaf, part, instance, scene, start] = self.all().map(|v| v.map(&mut f));
        State { leaf, part, instance, scene, start }
    }

    /// The word with the triangle's structure as what it is read from.
    fn opened(self, v: &View) -> State {
        let s = self;
        if let Some(p) = s.start.and_then(|x| v.place(x)) {
            let fits = !p.typed && p.node.is_some() && !matches!(p.base, Base::Part(_)) && p.at == 0;
            return if fits { State { start: None, instance: p.node, scene: Some(p.from), ..s } } else { s };
        }
        let Some(r) = s.part.and_then(|w| v.d.rays.raw.get(&v.one(w))) else { return s };
        let Some(p) = v.place(r.low) else {
            // Several walks go on in one place, each with its instance.
            let start = [Op::Or, Op::IntAdd].into_iter().find_map(|op| v.with_constant(r.low, op));
            return match start {
                Some((x, at)) if at as i32 + r.at == 60 => State { part: None, start: Some(x), ..s },
                _ => s,
            };
        };
        if p.typed || p.node.is_none() || matches!(p.base, Base::Part(_)) || p.at as i32 + r.at != 60 {
            return s;
        }
        State { part: None, instance: p.node, scene: Some(p.from), ..s }
    }
}

impl Writer<'_> {
    pub(super) fn state(&self, p: &Place) -> Option<State> {
        let empty = State { leaf: None, part: None, instance: None, scene: None, start: None };
        Some(match p.base {
            Base::Part(_) => State { leaf: Some(p.node?), part: Some(p.from), ..empty },
            _ => State { instance: Some(p.node?), scene: Some(p.from), ..empty },
        })
    }

    /// The one walk whose hit all of it belongs to.
    fn settled(&mut self, s: State) -> Option<usize> {
        let own = |x: Option<(usize, Which)>| x.filter(|x| x.1 == Which::Committed).map(|x| x.0);
        let k = own(self.pointer(s.instance?))?;
        if let Some(leaf) = s.leaf
            && own(self.pointer(leaf)) != Some(k)
        {
            return None;
        }
        let word = self.v.scene(s.scene?)?;
        (self.v.d.rays.words.get(&word)?.resource == self.walks[k].scene.resource).then_some(k)
    }

    /// The number `hit` as a word at the place being written; `None` where a
    /// way brings something else than hits.
    pub(super) fn merged(&mut self, s: State, hit: Hit) -> Option<Value> {
        let v = self.v;
        let s = s.opened(v).map(|x| v.plain(x));
        if let Some(k) = self.settled(s) {
            let got = self.hit(k, Which::Committed, hit);
            return Some(self.word(got));
        }
        // Without a hit nobody reads its numbers.
        if s.leaf.or(s.instance).is_some_and(|p| v.known(p) == Some(0)) {
            return Some(self.constant(0, Scalar::U32));
        }
        // The last of its registers that was given something.
        let last = s.all().into_iter().flatten().filter_map(|x| {
            let chosen = match v.op(x) {
                Op::Select => true,
                Op::Join(j) if v.sets.contains_key(&j) => false,
                _ => return None,
            };
            Some((v.d.graph.rank[v.home(x)?], chosen, x))
        });
        let (_, chosen, x) = last.max_by_key(|x| (x.0, x.1))?;
        if chosen {
            let when = v.args(x)[0];
            let arm = |k: usize| {
                s.map(|y| if v.op(y) == Op::Select && v.key(v.args(y)[0]) == v.key(when) { v.args(y)[k] } else { y })
            };
            let (yes, no) = (self.merged(arm(1), hit)?, self.merged(arm(2), hit)?);
            let when = self.read(self.at, when).ok()?;
            return Some(self.push(Op::Select, Ty::U32, &[when, yes, no]));
        }
        let Op::Join(j) = v.op(x) else { return None };
        let n = v.at.get(&j).copied()?;
        if self.gone[n].is_some() || self.test_of[n].is_some() {
            return None;
        }
        if let Some(&got) = self.merges.get(&(s, hit)) {
            return Some(got);
        }
        let into = self.join(Ty::U32);
        let got = self.p.add(self.def(Op::Join(into), Ty::U32, &[]));
        self.first[n].push(Stmt::Let(got));
        self.merges.insert((s, hit), got);
        for &(from, to, _) in &v.sets[&j] {
            let state = s.map(|y| match v.op(y) {
                Op::Join(j) if v.at.get(&j) == Some(&n) => {
                    v.sets.get(&j).into_iter().flatten().find(|w| w.0 == from).map_or(y, |w| w.2)
                }
                _ => y,
            });
            self.ways.push(Way { from, to, into, state, hit });
        }
        Some(got)
    }

    /// Stores on each way what [`Self::merged`] left to do.
    pub(super) fn merge(&mut self) -> Result<(), Refused> {
        let mut done: Vec<(usize, Join, Value)> = vec![];
        while let Some(w) = self.ways.pop() {
            let from = match (self.test_of[w.from], self.gone[w.from]) {
                (None, None) => w.from,
                (None, Some(k)) => self.places[k].out,
                _ => return Err(self.no("a hit that a ray walk brings into its own test")),
            };
            if !self.g.before[w.to].contains(&from) {
                continue;
            }
            let x = self.late(from, |me| {
                Ok(match me.merged(w.state, w.hit) {
                    Some(x) => x,
                    None => {
                        let why = me.no("a number of a hit that is not one walk's");
                        me.nothing(Ty::U32, why)
                    }
                })
            })?;
            // A walk has one place after it, whichever way it ends.
            match done.iter().find(|d| (d.0, d.1) == (from, w.into)) {
                Some(d) if self.alike(d.2, x) => {}
                Some(_) => return Err(self.no("a ray walk that leaves different numbers by its ways out")),
                None => {
                    done.push((from, w.into, x));
                    self.nodes[from].sets.push((w.to, w.into, x));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "merged_tests.rs"]
mod tests;
