//! Puts a query in the place of each walk. The walk's nodes go; what the
//! program did inside, its test of a triangle, stays and becomes the body of a
//! loop round `Proceed`. A number of the walk that is read outside becomes what
//! the query answers; one that is no such number stands for nothing, and a
//! program that needs it is refused.

mod answers;
mod merged;
mod settle;

use crate::hash::{Map as HashMap, Set as HashSet};

use super::super::Refused;
use super::super::lift::{DraftExit, DraftNode};
use super::super::values::Graph;
use super::fold::fold;
use answers::{Question, triangle};
use merged::{State, Way};
use super::view::{Base, View};
use super::walk::{Mask, Var, Walk, over, quotient};
use crate::clean::{
    Access, AccessId, Address, Binding, Clean, Compare, Def, Hit, Join, Op, Query, Resource, ResourceId, Scalar, Stmt, Trace, Ty,
    Value, What, Which,
};

type Made = Result<Value, Refused>;

/// The new nodes of a walk.
#[derive(Debug, Clone, Copy)]
struct Places {
    /// Starts the query.
    trace: usize,
    /// Asks for the next triangle.
    head: usize,
    /// Answers for the triangle's numbers, before the program's test.
    body: usize,
    /// Takes the hit, or ends the walk.
    take: usize,
    after_take: usize,
    end: usize,
    /// The way back to the head.
    back: usize,
    /// After the walk.
    out: usize,
}

struct Writer<'a> {
    v: &'a View<'a>,
    walks: &'a [Walk],
    places: Vec<Places>,
    p: Clean,
    nodes: Vec<DraftNode>,
    g: Graph,
    broken: Vec<(Join, Refused)>,
    /// Which walk took a node away, and which one's test it is part of.
    gone: Vec<Option<usize>>,
    test_of: Vec<Option<usize>>,
    /// Old numbers of a walk as new ones, by the node they were made for.
    made: HashMap<(usize, Value), Value>,
    /// A line that is one value now.
    other: HashMap<Value, Value>,
    /// Lines made while a node is written, and that node.
    now: Vec<Stmt>,
    at: usize,
    /// What a query was asked already, and where.
    hits: HashMap<(usize, bool, Hit), Vec<(usize, Value)>>,
    /// Lines for the start of a node.
    first: Vec<Vec<Stmt>>,
    constants: HashMap<(u32, Scalar), Value>,
    /// The program's variables of a walk: the join at the head and its content
    /// there.
    own: HashMap<(usize, Join), (Join, Value)>,
    /// Whether a number of a test takes the hit, as a join.
    takes: HashMap<Value, Value>,
    guards: HashMap<(usize, usize), bool>,
    pointers: HashMap<Value, Option<(usize, Which)>>,
    place: usize,
    /// Joins being made of the numbers they get.
    round: Vec<Value>,
    /// Hits that one walk or another took, as joins, and ways still to do.
    merges: HashMap<(State, Hit), Value>,
    ways: Vec<Way>,
}

fn scene_resource(p: &mut Clean, r: &Resource) -> ResourceId {
    let n = p.resources.iter().position(|x| x == r).unwrap_or_else(|| {
        p.resources.push(r.clone());
        p.resources.len() - 1
    });
    ResourceId(n as u32)
}

pub(super) fn build(v: &View, walks: &[Walk]) -> Result<(Clean, Vec<DraftNode>, Graph, Vec<(Join, Refused)>), Refused> {
    let n = v.d.nodes.len();
    let mut nodes = v.d.nodes.clone();
    let mut places = vec![];
    let (mut gone, mut test_of) = (vec![None; n], vec![None; n]);
    for (w, k) in walks.iter().zip(0..) {
        let base = nodes.len();
        let at = |i| base + i;
        places.push(Places { trace: at(0), head: at(1), body: at(2), take: at(3), after_take: at(4), end: at(5), back: at(6), out: at(7) });
        nodes.resize(base + 8, DraftNode::default());
        for b in 0..n {
            let test = w.test.as_ref().is_some_and(|t| t.has[b] || t.end == b);
            if test {
                test_of[b] = Some(k);
            } else if w.has[b] {
                gone[b] = Some(k);
            }
        }
    }
    let all = nodes.len();
    gone.resize(all, None);
    test_of.resize(all, None);
    let mut w = Writer {
        v,
        walks,
        places,
        p: v.d.p.clone(),
        nodes,
        g: v.d.graph.clone(),
        broken: v.d.broken.clone(),
        gone,
        test_of,
        made: HashMap::default(),
        other: HashMap::default(),
        now: vec![],
        at: 0,
        hits: HashMap::default(),
        first: vec![vec![]; all],
        constants: HashMap::default(),
        own: HashMap::default(),
        takes: HashMap::default(),
        guards: HashMap::default(),
        pointers: HashMap::default(),
        place: 0,
        round: vec![],
        merges: HashMap::default(),
        ways: vec![],
    };
    w.frame()?;
    w.g = w.graph()?;
    w.stack_starts();
    for k in 0..walks.len() {
        w.variables(k);
    }
    for b in w.g.order.clone() {
        w.at = b;
        w.node(b)?;
    }
    w.merge()?;
    for b in w.g.order.clone() {
        let first = std::mem::take(&mut w.first[b]);
        w.nodes[b].lines.splice(0..0, first);
    }
    w.settle()?;
    let tests: Vec<(usize, Places)> =
        walks.iter().zip(&w.places).filter_map(|(k, &at)| Some((k.test.as_ref()?.end, at))).collect();
    for &(end, at) in &tests {
        w.straight(end, at.take, at.after_take);
    }
    w.settle()?;
    for &(_, at) in &tests {
        w.straight(at.after_take, at.end, at.back);
    }
    w.settle()?;
    w.group_bytes();
    Ok((w.p, w.nodes, w.g, w.broken))
}

impl Writer<'_> {
    fn no(&self, what: impl Into<String>) -> Refused {
        Refused::not_yet(self.place, what)
    }

    fn graph(&self) -> Result<Graph, Refused> {
        let after = self.nodes.iter().map(|n| match n.exit {
            DraftExit::All(t) => vec![t],
            DraftExit::Split { yes, no, .. } => vec![yes, no],
            DraftExit::End => vec![],
        });
        Graph::new(vec![vec![]; self.nodes.len()], after.collect())
    }

    // The new flow.

    fn frame(&mut self) -> Result<(), Refused> {
        for k in 0..self.walks.len() {
            let (w, at) = (&self.walks[k], self.places[k]);
            self.place = w.place;
            let g = &self.v.d.graph;
            for &from in g.before[w.header].iter().filter(|&&b| !w.has[b]) {
                retarget(&mut self.nodes[from], w.header, at.trace);
            }
            let ways: Vec<(usize, usize)> = g
                .order
                .iter()
                .copied()
                .filter(|&n| w.has[n])
                .flat_map(|n| g.after[n].iter().filter(|&&t| !w.has[t]).map(move |&t| (n, t)))
                .collect();
            let to = ways.first().ok_or_else(|| self.no("a ray walk without an end"))?.1;
            if ways.iter().any(|x| x.1 != to) {
                return Err(self.no("a ray walk with more than one place after it"));
            }
            self.nodes[at.out].exit = DraftExit::All(to);
            let yes = self.constant(1, Scalar::Bool);
            let Some(t) = &w.test else {
                self.nodes[at.trace].exit = DraftExit::All(at.out);
                continue;
            };
            self.nodes[at.trace].exit = DraftExit::All(at.head);
            // The conditions come with the lines.
            self.nodes[at.head].exit = DraftExit::Split { when: yes, yes: at.body, no: at.out };
            self.nodes[at.body].exit = DraftExit::All(t.entry);
            self.nodes[t.end].exit = DraftExit::Split { when: yes, yes: at.take, no: at.after_take };
            self.nodes[at.take].exit = DraftExit::All(at.after_take);
            self.nodes[at.after_take].exit = DraftExit::Split { when: yes, yes: at.end, no: at.back };
            self.nodes[at.end].exit = DraftExit::All(at.back);
            self.nodes[at.back].exit = DraftExit::All(at.head);
        }
        // A walk through a structure without a node takes no hit: the way round
        // it is the walk itself.
        for b in 0..self.v.d.nodes.len() {
            if let DraftExit::Split { when, yes, no } = self.nodes[b].exit
                && self.v.home(when).is_some()
                && let Some(is) = self.starts(when)
            {
                self.nodes[b].exit = DraftExit::All(if is { yes } else { no });
            }
        }
        Ok(())
    }

    /// Whether `when` asks if a structure has a first node: true for yes.
    fn starts(&self, when: Value) -> Option<bool> {
        let v = self.v;
        let when = v.one(when);
        if v.op(when) == Op::BoolNot {
            return self.starts(v.args(when)[0]).map(|b| !b);
        }
        let (how, a, b) = v.compare(when)?;
        let root = |x: Value| {
            let raw = v.d.rays.raw.get(&v.plain(x))?;
            let place = v.place(raw.low)?;
            (matches!(place.base, Base::Scene(_)) && place.node.is_none() && place.at as i32 + raw.at == 48).then_some(())
        };
        match how {
            Compare::SignedLt if v.known(a) == Some(0) => root(b).map(|()| true),
            Compare::SignedLt if matches!(v.known(b), Some(0 | 1)) => root(a).map(|()| false),
            Compare::SignedLe if v.known(b) == Some(0) => root(a).map(|()| false),
            Compare::SignedLe if v.known(a) == Some(1) => root(b).map(|()| true),
            _ => None,
        }
    }

    /// The stack's first words, stored before the walk, go with it.
    fn stack_starts(&mut self) {
        let v = self.v;
        let group = |x: Value| match v.op(x) {
            Op::Access(a) => Some(v.d.p.access(a)).filter(|a| a.on.is_none()),
            _ => None,
        };
        let mut starts = vec![];
        for w in self.walks {
            for (n, x) in v.lines(&w.has) {
                if w.test.as_ref().is_some_and(|t| t.has[n]) {
                    continue;
                }
                let Some(Access { at: Address::Bytes(o), .. }) = group(x) else { continue };
                let Some(at) = o.value else { continue };
                let mut open = vec![at];
                let mut seen = std::collections::BTreeSet::new();
                while let Some(x) = open.pop() {
                    if !seen.insert(x) {
                        continue;
                    }
                    if v.home(x).is_some_and(|n| w.has[n]) {
                        open.extend(v.args(x));
                        if let Op::Join(j) = v.op(x) {
                            open.extend(v.sets.get(&j).into_iter().flatten().map(|s| s.2));
                        }
                    } else if v.known(x).is_none() {
                        starts.push(v.key(x));
                    }
                }
            }
        }
        for b in 0..v.d.nodes.len() {
            if self.gone[b].is_none() && self.test_of[b].is_none() {
                self.nodes[b].lines.retain(|s| {
                    let Stmt::Do(x) = *s else { return true };
                    let own = group(x).is_some_and(|a| {
                        let Address::Bytes(o) = a.at else { return false };
                        let end = matches!(a.what, What::Store { data, .. } if v.known(data) == Some(u32::MAX));
                        end && o.value.is_some_and(|at| starts.contains(&v.key(at)))
                    });
                    !own
                });
            }
        }
    }

    /// Without a line that uses it the group's memory was the stack.
    fn group_bytes(&mut self) {
        let used = self.nodes.iter().flat_map(|n| &n.lines).any(|s| {
            let (Stmt::Let(x) | Stmt::Do(x)) = *s else { return false };
            matches!(self.p.def(x).op, Op::Access(a) if self.p.access(a).on.is_none())
        });
        if !used {
            self.p.group_bytes = 0;
        }
    }

    // Values.

    fn constant(&mut self, bits: u32, scalar: Scalar) -> Value {
        if let Some(&v) = self.constants.get(&(bits, scalar)) {
            return v;
        }
        let v = self.p.add(Def { place: u32::MAX, ..self.def(Op::Constant(bits), Ty::one(scalar), &[]) });
        self.constants.insert((bits, scalar), v);
        v
    }

    fn def(&self, op: Op, ty: Ty, args: &[Value]) -> Def {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        Def { op, ty, args: all, uniform: false, precise: false, place: self.place as u32 }
    }

    fn push(&mut self, op: Op, ty: Ty, args: &[Value]) -> Value {
        if let Some(v) = self.folded(op, ty, args) {
            return v;
        }
        let v = self.p.add(self.def(op, ty, args));
        self.now.push(Stmt::Let(v));
        v
    }

    fn folded(&mut self, op: Op, ty: Ty, args: &[Value]) -> Option<Value> {
        let folded = fold(&self.p, op, ty, args)?;
        Some(match folded {
            super::fold::Folded::Same(v) => v,
            super::fold::Folded::Number(bits) => self.constant(bits, ty.scalar),
            super::fold::Folded::Again(when, [a, b]) => self.push(Op::Select, ty, &[when, a, b]),
            super::fold::Folded::Not(v) => self.push(Op::BoolNot, Ty::BOOL, &[v]),
        })
    }

    /// The same bits as a word.
    fn word(&mut self, v: Value) -> Value {
        match self.p.ty(v).scalar {
            Scalar::U32 => v,
            Scalar::Bool => {
                let (yes, no) = (self.constant(1, Scalar::U32), self.constant(0, Scalar::U32));
                self.push(Op::Select, Ty::U32, &[v, yes, no])
            }
            _ => self.push(Op::Bits, Ty::U32, &[v]),
        }
    }

    fn typed(&mut self, v: Value, ty: Ty) -> Value {
        if self.p.ty(v) == ty {
            return v;
        }
        let w = self.word(v);
        self.push(Op::Bits, ty, &[w])
    }

    fn join(&mut self, ty: Ty) -> Join {
        self.p.joins.push(ty);
        Join(self.p.joins.len() as u32 - 1)
    }

    /// A number that stands for nothing, and why.
    fn nothing(&mut self, ty: Ty, why: Refused) -> Value {
        let j = self.join(ty);
        self.broken.push((j, why));
        self.push(Op::Join(j), ty, &[])
    }

    /// Why `x` stands for nothing, where it does.
    fn refused(&self, x: Value) -> Option<Refused> {
        let Op::Join(j) = self.p.def(x).op else { return None };
        self.broken.iter().find(|b| b.0 == j).map(|b| b.1.clone())
    }

    fn hit(&mut self, k: usize, which: Which, hit: Hit) -> Value {
        if which == Which::Candidate && hit == Hit::Any {
            return self.constant(1, Scalar::Bool);
        }
        // The walk is before both askers, so an answer above still stands.
        let key = (k, which == Which::Committed, hit);
        let above = self.hits.get(&key).into_iter().flatten().find(|a| a.0 == self.at || self.g.dominates(a.0, self.at));
        if let Some(&(_, v)) = above {
            return v;
        }
        let v = self.push(Op::Hit { query: Query(k as u32), which, hit }, Ty::one(hit.scalar()), &[]);
        self.hits.entry(key).or_default().push((self.at, v));
        v
    }

    // Lines.

    /// The program's variables of a walk get a join at its head.
    fn variables(&mut self, k: usize) {
        let w = &self.walks[k];
        let at = self.places[k];
        let mut own: Vec<(Join, Join, Value)> = vec![];
        for (&j, var) in &w.vars {
            if let Var::Own { after, start } = var {
                own.push((j, *after, *start));
            }
        }
        own.sort_unstable();
        for (j, after, start) in own {
            let ty = self.p.joins[j.0 as usize];
            let head = self.join(ty);
            let read = self.p.add(self.def(Op::Join(head), ty, &[]));
            self.first[at.head].push(Stmt::Let(read));
            self.own.insert((k, j), (head, read));
            self.nodes[at.trace].sets.push((at.head, head, start));
            let end = w.test.as_ref().map_or(0, |t| t.end);
            let left = self.v.lines(&one_node(self.v.d.nodes.len(), end)).map(|l| l.1).find(|&x| self.v.op(x) == Op::Join(after));
            if let Some(x) = left {
                self.nodes[at.back].sets.push((at.head, head, x));
            }
        }
    }

    fn node(&mut self, n: usize) -> Result<(), Refused> {
        if n >= self.v.d.nodes.len() {
            return self.new_node(n);
        }
        let old = std::mem::take(&mut self.nodes[n].lines);
        self.now = vec![];
        let end_of = self.walks.iter().position(|w| w.test.as_ref().is_some_and(|t| t.end == n));
        for s in old {
            let (Stmt::Let(x) | Stmt::Do(x)) = s else {
                self.now.push(s);
                continue;
            };
            // The end of a test keeps the joins of its variables alone.
            if let Some(k) = end_of {
                let Op::Join(j) = self.p.def(x).op else { continue };
                if !self.walks[k].vars.values().any(|v| matches!(v, Var::Own { after, .. } if *after == j)) {
                    continue;
                }
            }
            self.place = self.p.def(x).place as usize;
            self.line(n, x, matches!(s, Stmt::Do(_)));
        }
        if let Some(k) = end_of {
            self.end_of_test(n, k)?;
        } else if let DraftExit::Split { when, yes, no } = self.nodes[n].exit {
            let w = self.operand(n, when);
            self.nodes[n].exit = match self.p.constant(w) {
                Some(b) => DraftExit::All(if b != 0 { yes } else { no }),
                None => DraftExit::Split { when: w, yes, no },
            };
        }
        if end_of.is_none() {
            self.sets(n)?;
        }
        self.nodes[n].lines = std::mem::take(&mut self.now);
        Ok(())
    }

    fn sets(&mut self, n: usize) -> Result<(), Refused> {
        let after = self.g.after[n].clone();
        let sets = std::mem::take(&mut self.nodes[n].sets);
        for (to, j, x) in sets {
            if !after.contains(&to) {
                continue;
            }
            // Into the end of a test: does the triangle count?
            let test = self.walks.iter().position(|w| w.test.as_ref().is_some_and(|t| t.end == to && t.has[n]));
            if let Some(k) = test
                && !self.walks[k].vars.values().any(|v| matches!(v, Var::Own { after, .. } if *after == j))
            {
                continue;
            }
            let x = self.operand(n, x);
            self.nodes[n].sets.push((to, j, x));
        }
        Ok(())
    }

    /// What node `n` reads for `x`; a number that is refused stands for nothing.
    fn operand(&mut self, n: usize, x: Value) -> Value {
        match self.read(n, x) {
            Ok(x) => x,
            Err(why) => self.nothing(self.v.def(x).ty, why),
        }
    }

    fn line(&mut self, n: usize, x: Value, acts: bool) {
        let v = self.v;
        let old = *v.def(x);
        if !acts {
            let got = match self.asked_outside(x) {
                Some(got) => Ok(Some(got)),
                None => match self.candidate(n, x) {
                    Some(got) => Ok(Some(got)),
                    None => self.attribute(x),
                },
            };
            match got {
                Ok(Some(got)) => {
                    let got = self.typed(got, old.ty);
                    self.other.insert(x, got);
                    return;
                }
                Ok(None) => {}
                Err(why) => {
                    let got = self.nothing(old.ty, why);
                    self.other.insert(x, got);
                    return;
                }
            }
            // A pointer is no number any more, but where it only moves.
            let moves = matches!(old.op, Op::Join(_) | Op::Select | Op::Bits | Op::FirstLane | Op::Access(_));
            if !moves && v.args(x).iter().any(|&a| self.pointer_like(a)) {
                let why = Refused::not_yet(old.place as usize, "a node pointer of a ray walk as a number");
                let got = self.nothing(old.ty, why);
                self.other.insert(x, got);
                return;
            }
        }
        let mut d = old;
        let args: Vec<Value> = v.args(x).iter().map(|&a| self.operand(n, a)).collect();
        d.args[..args.len()].copy_from_slice(&args);
        if let Op::Access(a) = d.op {
            let mut list = vec![];
            v.d.p.access(a).each_value(|x| list.push(x));
            let list: Vec<Value> = list.into_iter().map(|x| self.operand(n, x)).collect();
            let mut list = list.into_iter();
            self.p.accesses[a.0 as usize].each_value_mut(|x| *x = list.next().unwrap_or(*x));
        } else if !acts && let Some(same) = self.folded(d.op, d.ty, &args) {
            self.other.insert(x, same);
            return;
        }
        self.p.values[x.0 as usize] = d;
        self.now.push(if acts { Stmt::Do(x) } else { Stmt::Let(x) });
    }

    /// A number the program's test makes of what the node test gave.
    fn candidate(&mut self, n: usize, x: Value) -> Option<Value> {
        let k = self.test_of[n]?;
        if self.front(k, x) == Some(true) {
            return Some(self.face(k, Which::Candidate));
        }
        let hit = triangle(quotient(self.v, &self.walks[k].gives, x)?);
        Some(self.hit(k, Which::Candidate, hit))
    }

    fn asked_outside(&mut self, x: Value) -> Option<Value> {
        let q = self.question(x)?;
        let (k, which) = match q {
            Question::Pointer(k, which, _) => (k, which),
            Question::Limit(k, _) => (k, Which::Committed),
            Question::Always(_) => (0, Which::Committed),
        };
        self.asked(0, k, x, which, false).ok().flatten()
    }

    /// Whether the value the program's test stores as the nearest distance is
    /// the new one, in node `n`.
    fn takes(&mut self, n: usize, k: usize, x: Value) -> Made {
        let (v, w) = (self.v, &self.walks[k]);
        let x = v.plain(x);
        if quotient(v, &w.gives, x) == Some(0) {
            return Ok(self.constant(1, Scalar::Bool));
        }
        let near = w.vars.iter().any(|(j, var)| {
            v.op(x) == Op::Join(*j) && matches!(var, Var::Taken { from, .. } if quotient(v, &w.gives, v.plain(*from)) == Some(0))
        });
        if near {
            return Ok(self.constant(0, Scalar::Bool));
        }
        if let Some(&t) = self.takes.get(&x) {
            return Ok(t);
        }
        match (v.op(x), v.args(x)) {
            (Op::Select, &[when, yes, no]) => {
                let when = self.read(n, when)?;
                let (yes, no) = (self.takes(n, k, yes)?, self.takes(n, k, no)?);
                Ok(self.push(Op::Select, Ty::BOOL, &[when, yes, no]))
            }
            (Op::Join(j), _) if v.at.get(&j).is_some_and(|&b| w.test.as_ref().is_some_and(|t| t.has[b])) => {
                let at = v.at[&j];
                let new = self.join(Ty::BOOL);
                let got = self.p.add(self.def(Op::Join(new), Ty::BOOL, &[]));
                self.first[at].push(Stmt::Let(got));
                self.takes.insert(x, got);
                for &(from, to, y) in &v.sets[&j] {
                    if self.g.rank[from] == usize::MAX {
                        continue;
                    }
                    let y = self.late(from, |w| w.takes(from, k, y))?;
                    self.nodes[from].sets.push((to, new, y));
                }
                Ok(got)
            }
            _ => Err(self.no("a ray walk that takes a hit at another distance")),
        }
    }

    /// Whether the program's test itself ends the walk.
    fn stops(&mut self, n: usize, k: usize, x: Value, seen: &mut HashMap<Value, Value>) -> Made {
        let (v, w) = (self.v, &self.walks[k]);
        let x = v.plain(x);
        if let Some(is) = v.known(x) {
            return Ok(self.constant(u32::from(is == 0), Scalar::Bool));
        }
        if let Some(&t) = seen.get(&x) {
            return Ok(t);
        }
        match (v.op(x), v.args(x)) {
            (Op::Select, &[when, yes, no]) => {
                let when = self.read(n, when)?;
                let (yes, no) = (self.stops(n, k, yes, seen)?, self.stops(n, k, no, seen)?);
                Ok(self.push(Op::Select, Ty::BOOL, &[when, yes, no]))
            }
            (Op::Join(j), _) if v.at.get(&j).is_some_and(|&b| w.test.as_ref().is_some_and(|t| t.has[b])) => {
                let at = v.at[&j];
                let new = self.join(Ty::BOOL);
                let got = self.p.add(self.def(Op::Join(new), Ty::BOOL, &[]));
                self.first[at].push(Stmt::Let(got));
                seen.insert(x, got);
                for &(from, to, y) in &v.sets[&j] {
                    let y = self.late(from, |w| w.stops(from, k, y, seen))?;
                    self.nodes[from].sets.push((to, new, y));
                }
                Ok(got)
            }
            _ => Err(self.no("a ray walk that ends in a way that is not known")),
        }
    }

    /// Runs `f` with its lines at the end of node `n`, which is written already
    /// or being so.
    fn late<T>(&mut self, n: usize, f: impl FnOnce(&mut Self) -> Result<T, Refused>) -> Result<T, Refused> {
        let now = std::mem::take(&mut self.now);
        let at = std::mem::replace(&mut self.at, n);
        let r = f(self);
        self.at = at;
        let lines = std::mem::replace(&mut self.now, now);
        self.nodes[n].lines.extend(lines);
        r
    }

    /// Takes the hit or not, and goes on or not.
    fn end_of_test(&mut self, n: usize, k: usize) -> Result<(), Refused> {
        let (v, w, at) = (self.v, &self.walks[k], self.places[k]);
        let Some(t) = &w.test else { return Ok(()) };
        self.place = w.place;
        self.nodes[n].sets.clear();
        let mut both = [Value::NONE; 2];
        let mut seen = HashMap::default();
        // With the flag that ends at the first hit, taking one says it.
        let first = w.flags & 4 != 0;
        let mut taken: HashMap<usize, Value> = HashMap::default();
        for (slot, j) in both.iter_mut().zip([Some(t.time), t.goes]) {
            let Some(j) = j else {
                *slot = self.constant(0, Scalar::Bool);
                continue;
            };
            let new = self.join(Ty::BOOL);
            let got = self.p.add(self.def(Op::Join(new), Ty::BOOL, &[]));
            self.first[n].push(Stmt::Let(got));
            *slot = got;
            for &(from, to, x) in v.sets[&j].iter().filter(|s| t.has[s.0]) {
                let x = if j == t.time {
                    let x = self.late(from, |w| w.takes(from, k, x))?;
                    taken.insert(from, x);
                    x
                } else {
                    let take = taken.get(&from).copied().filter(|_| first);
                    self.late(from, |w| {
                        let stops = w.stops(from, k, x, &mut seen)?;
                        let Some(take) = take else { return Ok(stops) };
                        let not = w.push(Op::BoolNot, Ty::BOOL, &[take]);
                        Ok(w.push(Op::BoolAnd, Ty::BOOL, &[stops, not]))
                    })?
                };
                self.nodes[from].sets.push((to, new, x));
            }
        }
        self.nodes[n].exit = DraftExit::Split { when: both[0], yes: at.take, no: at.after_take };
        self.nodes[at.after_take].exit = DraftExit::Split { when: both[1], yes: at.end, no: at.back };
        Ok(())
    }

    fn new_node(&mut self, n: usize) -> Result<(), Refused> {
        let Some(k) = self.places.iter().position(|p| (p.trace..=p.out).contains(&n)) else { return Ok(()) };
        let (w, at) = (&self.walks[k], self.places[k]);
        let q = Query(k as u32);
        self.now = vec![];
        self.place = w.place;
        if n == at.trace {
            self.start(n, k)?;
        } else if n == at.head {
            let p = self.push(Op::Proceed(q), Ty::BOOL, &[]);
            self.nodes[n].exit = DraftExit::Split { when: p, yes: at.body, no: at.out };
        } else if n == at.take || n == at.end {
            let op = if n == at.take { Op::Commit(q) } else { Op::Abort(q) };
            let v = self.p.add(self.def(op, Ty::U32, &[]));
            self.now.push(Stmt::Do(v));
        } else if n == at.out {
            self.leave(n, k)?;
        }
        if n != at.out {
            self.sets(n)?;
        }
        let lines = std::mem::take(&mut self.now);
        self.nodes[n].lines.extend(lines);
        Ok(())
    }

    fn start(&mut self, n: usize, k: usize) -> Result<(), Refused> {
        let w = &self.walks[k];
        let q = Query(k as u32);
        let mut ray = [Value::NONE; 8];
        for (to, &x) in ray.iter_mut().zip(&w.ray) {
            let x = self.read(n, x)?;
            *to = self.typed(x, Ty::one(Scalar::F32));
        }
        let mask = match w.mask {
            Mask::Known(k) => self.constant(k, Scalar::U32),
            Mask::Low(x) => self.read(n, x)?,
            Mask::High(x) => {
                let (x, by) = (self.read(n, x)?, self.constant(24, Scalar::U32));
                self.push(Op::ShiftRight, Ty::U32, &[x, by])
            }
        };
        let mask = self.word(mask);
        let more = w.more.map(|x| self.read(n, x)).transpose()?;
        let limit = w.limit.map(|x| self.read(n, x)).transpose()?;
        let index = w.scene.index.map(|x| self.read(n, x)).transpose()?;
        let resource = scene_resource(&mut self.p, &w.scene.resource);
        self.p.accesses.push(Access {
            on: Some(Binding { resource, index, per_lane: false }),
            at: Address::Whole,
            what: What::Trace(Trace { query: q, flags: w.flags, more, mask, ray, limit }),
            field: None,
            coherent: false,
        });
        let id = AccessId(self.p.accesses.len() as u32 - 1);
        let v = self.p.add(self.def(Op::Access(id), Ty::U32, &[]));
        self.now.push(Stmt::Do(v));
        if w.test.is_none() {
            let v = self.p.add(self.def(Op::Proceed(q), Ty::BOOL, &[]));
            self.now.push(Stmt::Do(v));
        }
        Ok(())
    }

    /// What the walk leaves in the joins of the place after it.
    fn leave(&mut self, n: usize, k: usize) -> Result<(), Refused> {
        let (v, w) = (self.v, &self.walks[k]);
        let DraftExit::All(to) = self.nodes[n].exit else { return Ok(()) };
        let g = &v.d.graph;
        let rounds: Vec<usize> = g.loops.iter().map(|l| l.header).filter(|&h| w.has[h]).collect();
        let mut sets: HashMap<Join, Vec<(bool, Value)>> = HashMap::default();
        for b in (0..w.has.len()).filter(|&b| w.has[b]) {
            // A way round the whole walk takes no hit.
            let round = !rounds.iter().any(|&h| g.dominates(h, b));
            for &(t, j, x) in &v.d.nodes[b].sets {
                if t == to {
                    sets.entry(j).or_default().push((round, x));
                }
            }
        }
        let mut sets: Vec<_> = sets.into_iter().collect();
        sets.sort_by_key(|s| s.0);
        for (j, all) in sets {
            let mut got: Vec<Value> = vec![];
            let mut without: Vec<Value> = vec![];
            for (round, x) in all {
                let x = self.operand(n, x);
                let list = if round { &mut without } else { &mut got };
                if !list.contains(&x) {
                    list.push(x);
                }
            }
            if let [x, ..] = got[..] {
                let missed = self.missed(k, x);
                without.retain(|&y| !self.alike(missed, y));
            }
            got.append(&mut without);
            let same = got.windows(2).all(|p| self.alike(p[0], p[1]));
            let x = match got[..] {
                [x, ..] if same => x,
                _ => {
                    // A number that is refused has its own reason.
                    let own = got.iter().find_map(|&x| self.refused(x));
                    let why = own.unwrap_or_else(|| {
                        Refused::not_yet(w.place, "a ray walk that leaves different numbers by its ways out")
                    });
                    self.nothing(v.d.p.joins[j.0 as usize], why)
                }
            };
            self.nodes[n].sets.push((to, j, x));
        }
        Ok(())
    }

    /// What the new value `x` is where walk `k` took no hit.
    fn missed(&self, k: usize, x: Value) -> Value {
        let d = self.p.def(x);
        let any = |v: Value| matches!(self.p.def(v).op, Op::Hit { query, which: Which::Committed, hit: Hit::Any } if query.0 == k as u32);
        if d.op == Op::Select && any(d.args[0]) { d.args[2] } else { x }
    }

    /// Two new values made alike.
    fn alike(&self, a: Value, b: Value) -> bool {
        if a == b {
            return true;
        }
        let (x, y) = (self.p.def(a), self.p.def(b));
        let ops = x.op == y.op && x.ty == y.ty && (x.op.pure() || matches!(x.op, Op::Hit { .. }));
        ops && x.args.iter().zip(&y.args).all(|(&a, &b)| a == b || a != Value::NONE && b != Value::NONE && self.alike(a, b))
    }
}

fn one_node(all: usize, n: usize) -> Vec<bool> {
    let mut has = vec![false; all];
    has[n] = true;
    has
}

fn retarget(node: &mut DraftNode, from: usize, to: usize) {
    let new = |t: &mut usize| {
        if *t == from {
            *t = to;
        }
    };
    match &mut node.exit {
        DraftExit::All(t) => new(t),
        DraftExit::Split { yes, no, .. } => {
            new(yes);
            new(no);
        }
        DraftExit::End => {}
    }
    node.sets.retain(|s| s.0 != from);
}
