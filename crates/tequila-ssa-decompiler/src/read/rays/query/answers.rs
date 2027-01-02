//! What the numbers of a walk are as answers of its query.

use super::super::corner::corner;
use super::super::view::Place;
use super::*;

/// Whose hit a word belongs to.
#[derive(Debug, Clone, Copy)]
pub(super) enum Owner {
    Walk(usize, Which),
    Several(State),
}

/// Number `m` of a node test over its second one.
pub(super) fn triangle(m: usize) -> Hit {
    if m == 0 { Hit::Time } else { Hit::Barycentric(m as u8 - 2) }
}

/// What a condition of the walk asks.
pub(super) enum Question {
    /// Whether there is a hit, or whether there is none.
    Pointer(usize, Which, bool),
    Always(bool),
    /// Whether the walk came to its limit, or stayed below.
    Limit(usize, bool),
}

impl Question {
    fn not(self) -> Self {
        match self {
            Question::Pointer(k, which, is) => Question::Pointer(k, which, !is),
            Question::Always(is) => Question::Always(!is),
            Question::Limit(k, is) => Question::Limit(k, !is),
        }
    }
}

impl Writer<'_> {
    /// Whether the way to `n` asked that walk `k` took a hit.
    pub(super) fn guarded(&mut self, n: usize, k: usize) -> bool {
        if let Some(&g) = self.guards.get(&(n, k)) {
            return g;
        }
        let splits: Vec<(Value, usize, usize)> = (0..self.v.d.nodes.len())
            .filter(|&b| self.g.rank[b] != usize::MAX && b != n && self.g.dominates(b, n))
            .filter_map(|b| match self.nodes[b].exit {
                DraftExit::Split { yes, no, .. } if self.v.split(b).is_some_and(|s| (s.1, s.2) == (yes, no)) => self.v.split(b),
                _ => None,
            })
            .collect();
        let only = |g: &Graph, t: usize| g.before[t].len() == 1 && g.dominates(t, n);
        let found = splits.into_iter().any(|(when, yes, no)| {
            only(&self.g, yes) && self.says(when, true, k) || only(&self.g, no) && self.says(when, false, k)
        });
        self.guards.insert((n, k), found);
        found
    }

    /// Whether `when` being `is` means that walk `k` took a hit.
    pub(super) fn says(&mut self, when: Value, is: bool, k: usize) -> bool {
        let v = self.v;
        let when = v.one(when);
        match (v.op(when), v.args(when)) {
            (Op::BoolNot, &[a]) => self.says(a, !is, k),
            (Op::BoolAnd, &[a, b]) if is => self.says(a, is, k) || self.says(b, is, k),
            (Op::BoolOr, &[a, b]) if !is => self.says(a, is, k) || self.says(b, is, k),
            (Op::Compare(how @ (Compare::IntNe | Compare::IntEq)), &[a, b]) => {
                let other = if v.known(a) == Some(0) { b } else { a };
                let zero = v.known(a) == Some(0) || v.known(b) == Some(0);
                zero && (how == Compare::IntNe) == is && self.pointer(other) == Some((k, Which::Committed))
            }
            _ => false,
        }
    }

    /// The hit a node pointer belongs to.
    pub(super) fn pointer(&mut self, x: Value) -> Option<(usize, Which)> {
        if let Some(&p) = self.pointers.get(&x) {
            return p;
        }
        let v = self.v;
        let taken = |j: Join| self.walks.iter().any(|w| matches!(w.vars.get(&j), Some(Var::Taken { .. })));
        let tested = |j: Join| self.walks.iter().any(|w| w.nodes.iter().any(|&n| v.op(n) == Op::Join(j)));
        let mut found = std::collections::BTreeSet::new();
        for s in v.sources(x, true, &|j| taken(j) || tested(j)) {
            if v.known(s).is_some() {
                continue;
            }
            let owner = self.walks.iter().enumerate().find_map(|(k, w)| {
                if w.nodes.contains(&s) {
                    return Some((k, Which::Candidate));
                }
                let Op::Join(j) = v.op(s) else { return None };
                let Some(Var::Taken { from, .. }) = w.vars.get(&j) else { return None };
                self.tests(k, *from).then_some((k, Which::Committed))
            });
            found.insert(owner.map(|(k, w)| (k, w == Which::Candidate)));
        }
        // The new number of a taken one stands beside the old.
        let committed = found.iter().flatten().any(|x| !x.1);
        let list: Vec<_> = found.iter().filter(|x| !(committed && x.is_some_and(|x| x.1))).collect();
        let p = match list[..] {
            [&Some((k, candidate))] => Some((k, if candidate { Which::Candidate } else { Which::Committed })),
            _ => None,
        };
        self.pointers.insert(x, p);
        p
    }

    /// Whether `x` is a pointer one of the walk's tests was given.
    pub(super) fn tests(&self, k: usize, x: Value) -> bool {
        let (v, w) = (self.v, &self.walks[k]);
        let tested = |j: Join| w.nodes.iter().any(|&n| v.op(n) == Op::Join(j));
        let all = v.sources(x, true, &|j| tested(j) || v.at.get(&j).is_none_or(|&n| !w.has[n]));
        all.iter().any(|s| w.nodes.contains(s)) && all.iter().all(|&s| w.nodes.contains(&s) || v.known(s).is_some())
    }

    /// The new value that node `n` reads for the old `x`.
    pub(super) fn read(&mut self, n: usize, x: Value) -> Made {
        if let Some(&o) = self.other.get(&x) {
            return Ok(o);
        }
        let Some(home) = self.v.home(x) else { return Ok(x) };
        let Some(k) = self.gone[home] else { return Ok(x) };
        if let Some(&m) = self.made.get(&(n, x)) {
            return Ok(m);
        }
        let inside = self.test_of.get(n).copied().flatten() == Some(k) || n == self.places[k].body;
        let m = self.answer(n, k, x, inside)?;
        self.made.insert((n, x), m);
        Ok(m)
    }

    /// A number of walk `k`, read in its test (`inside`) or after it.
    pub(super) fn answer(&mut self, n: usize, k: usize, x: Value, inside: bool) -> Made {
        let (v, w) = (self.v, &self.walks[k]);
        let outside = |j: Join| v.at.get(&j).is_none_or(|&n| !w.has[n]);
        let end = w.test.as_ref().map(|t| t.end);
        // A taken number may be a register of the walk itself.
        let given = |j: Join| w.vars.values().any(|x| matches!(x, Var::Taken { from, .. } if v.op(v.plain(*from)) == Op::Join(j)));
        let var = |j: Join| w.vars.contains_key(&j) || given(j) || v.at.get(&j).copied() == end && end.is_some();
        if matches!(v.op(v.plain(x)), Op::Join(_) | Op::Select) {
            let all = v.sources_in(x, true, Some(&w.has), &|j| outside(j) || var(j));
            let named = |s: Value| match v.op(s) {
                Op::Join(j) if w.vars.contains_key(&j) => Some(j),
                Op::Join(j) => w.vars.iter().find(|x| matches!(x.1, Var::Own { after, .. } if *after == j)).map(|x| *x.0),
                _ => None,
            };
            let mut names: Vec<Join> = all.iter().filter_map(|&s| named(s)).collect();
            names.sort_unstable();
            names.dedup();
            if let [j] = names[..] {
                let ty = v.def(x).ty;
                let rest: Vec<Value> = all.into_iter().filter(|&s| named(s).is_none()).collect();
                match w.vars[&j].clone() {
                    Var::Own { start, .. } => {
                        if rest.iter().all(|&s| v.key(s) == v.key(start)) {
                            let own = self.own[&(k, j)].1;
                            return Ok(self.typed(own, ty));
                        }
                    }
                    Var::Taken { from, start } => {
                        let (from_key, start_key) = (v.key(v.plain(from)), start.map(|s| v.key(v.plain(s))));
                        // The end of the test has a join for it too.
                        let part = |s: Value| match v.op(s) {
                            Op::Join(j) => v.at.get(&j).copied() == end,
                            _ => false,
                        };
                        let fits = |s: Value| {
                            let key = v.key(v.plain(s));
                            key == from_key || Some(key) == start_key || part(s) || self.tests(k, from) && w.nodes.contains(&s)
                        };
                        if rest.iter().all(|&s| fits(s) || self.tests(k, from) && v.known(s) == Some(0)) {
                            let got = self.taken(n, k, from, start)?;
                            return Ok(self.typed(got, ty));
                        }
                    }
                }
            }
        }
        self.express(n, k, x, if inside { Which::Candidate } else { Which::Committed }, inside)
    }

    /// The nearest hit's number that a new hit has as `from`.
    pub(super) fn taken(&mut self, n: usize, k: usize, from: Value, start: Option<Value>) -> Made {
        let known = self.guarded(n, k);
        if self.tests(k, from) {
            let any = self.hit(k, Which::Committed, Hit::Any);
            return Ok(self.word(any));
        }
        let got = self.express(n, k, from, Which::Committed, true)?;
        let got = self.word(got);
        let Some(start) = start.filter(|_| !known) else { return Ok(got) };
        if let Op::Join(j) = self.v.op(self.v.plain(start))
            && self.v.d.broken.iter().any(|b| b.0 == j)
        {
            return Ok(got);
        }
        let start = self.read(n, start)?;
        let start = self.word(start);
        let any = self.hit(k, Which::Committed, Hit::Any);
        Ok(self.push(Op::Select, Ty::U32, &[any, got, start]))
    }

    /// `x`, made of what the walk knows of the triangle it stands at, for
    /// `which` hit. `fresh`: the numbers of that triangle may be asked for.
    pub(super) fn express(&mut self, n: usize, k: usize, x: Value, which: Which, fresh: bool) -> Made {
        let (v, w) = (self.v, &self.walks[k]);
        let ty = v.def(x).ty;
        if v.home(x).is_none() {
            return Ok(x);
        }
        let place = v.def(x).place as usize;
        let refuse = |what: &str| Err(Refused::not_yet(place, what));
        let gives = w.gives;
        if gives.contains(&v.plain(x)) || quotient(v, &gives, x).is_some() || over(v, &gives, x) {
            if !fresh {
                return refuse("a number of a ray walk's last test, read after the walk");
            }
            let hit = match quotient(v, &gives, x) {
                Some(m) => triangle(m),
                None => return refuse("a number of a ray walk's test that no query has"),
            };
            return Ok(self.hit(k, which, hit));
        }
        if let Some(c) = self.asked(n, k, x, which, fresh)? {
            return Ok(c);
        }
        if let Some(a) = self.attribute(x)? {
            return Ok(a);
        }
        let d = *v.def(x);
        match d.op {
            Op::Join(_) => {
                let one = v.one(x);
                if one != x && !matches!(v.op(one), Op::Join(_)) {
                    if self.round.contains(&x) {
                        return refuse("a number of a ray walk made of itself");
                    }
                    self.round.push(x);
                    let got = self.inner(n, k, one, which, fresh);
                    self.round.pop();
                    return Ok(self.typed(got?, ty));
                }
                if self.pointer(x).is_some_and(|p| p.1 == Which::Candidate) && fresh {
                    return refuse("a node pointer of a ray walk as a number");
                }
                refuse("a number of a ray walk, read outside it")
            }
            Op::Access(a) => {
                let a = *v.d.p.access(a);
                let read = matches!(a.what, What::Load { .. }) && a.on.is_some();
                if !read {
                    return refuse("a line of a ray walk, read outside it");
                }
                let mut fail = None;
                let mut copy = a;
                let mut list = vec![];
                a.each_value(|x| list.push(x));
                let mut new = vec![];
                for x in list {
                    match self.inner(n, k, x, which, fresh) {
                        Ok(x) => new.push(x),
                        Err(e) => fail = fail.or(Some(e)),
                    }
                }
                if let Some(e) = fail {
                    return Err(e);
                }
                let mut new = new.into_iter();
                copy.each_value_mut(|x| *x = new.next().unwrap_or(*x));
                self.p.accesses.push(copy);
                let id = AccessId(self.p.accesses.len() as u32 - 1);
                Ok(self.push(Op::Access(id), d.ty, &[]))
            }
            Op::LaneIndex => Ok(self.push(d.op, d.ty, &[])),
            op if op.pure() || op == Op::FirstLane => {
                let mut args = vec![];
                for &a in v.args(x) {
                    if self.pointer_like(a) {
                        return refuse("a node pointer of a ray walk as a number");
                    }
                    args.push(self.inner(n, k, a, which, fresh)?);
                }
                Ok(self.push(op, d.ty, &args))
            }
            _ => refuse("a line of a ray walk, read outside it"),
        }
    }

    pub(super) fn inner(&mut self, n: usize, k: usize, x: Value, which: Which, fresh: bool) -> Made {
        if self.v.home(x).is_some_and(|h| self.gone[h] == Some(k)) {
            if matches!(self.v.op(self.v.plain(x)), Op::Join(_)) && !(fresh && which == Which::Committed) {
                return self.answer(n, k, x, which == Which::Candidate);
            }
            return self.express(n, k, x, which, fresh);
        }
        self.read(n, x)
    }

    /// Whether `x` carries a node pointer.
    pub(super) fn pointer_like(&mut self, x: Value) -> bool {
        self.v.def(x).ty == Ty::U32 && matches!(self.v.op(self.v.plain(x)), Op::Join(_) | Op::Select) && self.pointer(x).is_some()
    }

    /// Questions about a hit: is there one, is its triangle seen from the
    /// front, did the walk stop early.
    pub(super) fn asked(&mut self, _n: usize, k: usize, x: Value, which: Which, fresh: bool) -> Result<Option<Value>, Refused> {
        let v = self.v;
        if let Some(face) = self.front(k, x) {
            if !fresh || !face {
                return Ok(None);
            }
            return Ok(Some(self.face(k, which)));
        }
        self.question(x)
            .map(|q| match q {
                Question::Pointer(k, which, is) => {
                    let any = self.hit(k, which, Hit::Any);
                    if is { any } else { self.push(Op::BoolNot, Ty::BOOL, &[any]) }
                }
                Question::Always(is) => self.constant(u32::from(is), v.def(x).ty.scalar),
                Question::Limit(k, is) => {
                    if self.walks[k].limit.is_none() {
                        return self.constant(u32::from(!is), Scalar::Bool);
                    }
                    let any = self.hit(k, Which::Committed, Hit::Limit);
                    if is { any } else { self.push(Op::BoolNot, Ty::BOOL, &[any]) }
                }
            })
            .map_or(Ok(None), |v| Ok(Some(v)))
    }

    /// The number a hit has for the side it is seen from.
    pub(super) fn face(&mut self, k: usize, which: Which) -> Value {
        let front = self.hit(k, which, Hit::FrontFace);
        let (a, b) = (self.constant(0xFE, Scalar::U32), self.constant(0xFF, Scalar::U32));
        self.push(Op::Select, Ty::U32, &[front, a, b])
    }

    pub(super) fn question(&mut self, x: Value) -> Option<Question> {
        let v = self.v;
        // A leaf that is hit is a triangle, whose type is below 4.
        if let Some((p, 4)) = v.with_constant(x, Op::And)
            && self.pointer(p).is_some()
        {
            return Some(Question::Always(false));
        }
        let (how, a, b) = v.compare(x)?;
        let typed = |x: Value| v.with_constant(x, Op::And).filter(|x| matches!(x.1, 4 | 7)).map(|x| x.0);
        match how {
            Compare::IntEq | Compare::IntNe => {
                let (known, other) = if v.known(a).is_some() { (v.known(a), b) } else { (v.known(b), a) };
                if let (Some(k), Some((when, yes, no))) = (known, v.flag(other))
                    && (yes == k) != (no == k)
                {
                    let is = (yes == k) == (how == Compare::IntEq);
                    return self.question(when).map(|q| if is { q } else { q.not() });
                }
                // No walk makes that many steps: how a limit is left out.
                if known == Some(u32::MAX) && self.walks.iter().any(|w| w.limit.is_none() && self.counts(w, other)) {
                    return Some(Question::Always(how == Compare::IntNe));
                }
                let other = if v.known(a) == Some(0) { b } else { a };
                if v.known(a) != Some(0) && v.known(b) != Some(0) {
                    return None;
                }
                let (k, which) = self.pointer(other)?;
                Some(Question::Pointer(k, which, how == Compare::IntNe))
            }
            Compare::UnsignedLt if v.known(b) == Some(4) && typed(a).is_some_and(|p| self.pointer(p).is_some()) => {
                Some(Question::Always(true))
            }
            Compare::UnsignedLt | Compare::UnsignedLe => {
                let k = |x: Value| self.walks.iter().position(|w| self.counts(w, x));
                match (k(a), k(b)) {
                    (None, Some(k)) => Some(Question::Limit(k, true)),
                    (Some(k), None) => Some(Question::Limit(k, false)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether `x` counts the steps of `w`.
    pub(super) fn counts(&self, w: &Walk, x: Value) -> bool {
        let v = self.v;
        let home = |x: Value| v.home(x).is_some_and(|n| w.has[n]);
        v.counts(x) && v.sources(x, true, &|_| false).iter().any(|&s| home(s))
    }

    /// Whether `x` is the number a hit has for the side it is seen from:
    /// `Some(true)` for the plain one.
    pub(super) fn front(&self, k: usize, x: Value) -> Option<bool> {
        let (v, gives) = (self.v, &self.walks[k].gives);
        if v.op(x) != Op::Xor {
            return None;
        }
        let &[a, b] = v.args(x) else { return None };
        let turned = |x: Value| matches!(*v.args(x), [_, at, n] if v.op(x) == Op::UnsignedField && v.known(at) == Some(1) && v.known(n) == Some(1));
        let side = |x: Value| {
            let x = v.one(x);
            let &[when, a, b] = v.args(x) else { return false };
            let fits = v.op(x) == Op::Select && v.known(a) == Some(0xFE) && v.known(b) == Some(0xFF);
            fits && v.compare(when).is_some_and(|(how, a, b)| {
                how == Compare::FloatLt && v.known(a) == Some(0) && (over(v, gives, b) || v.plain(b) == gives[1])
            })
        };
        (turned(v.one(a)) && side(b) || turned(v.one(b)) && side(a)).then_some(true)
    }

    /// A word read from the structure as what a query says of the hit, or a
    /// step on such a word.
    pub(super) fn attribute(&mut self, x: Value) -> Result<Option<Value>, Refused> {
        let v = self.v;
        let raw = |x: Value| Some(v.one(x)).filter(|x| v.d.rays.raw.contains_key(x));
        if let Some(r) = raw(x) {
            if self.is_scale(r) {
                return Ok(Some(self.constant(0, Scalar::U32)));
            }
            let found = self.node_word(r).or_else(|| match self.node_place(r)? {
                // With something else in the high byte, for who does not read that.
                (owner, false, 48) if v.low_only(x, 24) => Some((owner, Hit::InstanceId)),
                (owner, false, 52) if v.low_only(x, 24) => Some((owner, Hit::Contribution)),
                _ => None,
            });
            let Some((owner, hit)) = found else { return Ok(None) };
            let Some(got) = self.ask(owner, hit) else { return Ok(None) };
            return Ok(Some(self.word(got)));
        }
        // The high byte of these words is something else.
        let args = v.args(x);
        let Some(r) = args.first().and_then(|&a| raw(a)).or_else(|| args.get(1).and_then(|&a| raw(a))) else {
            return Ok(None);
        };
        let Some((owner, leaf, at)) = self.node_place(r) else { return Ok(None) };
        let hit = match (leaf, at) {
            (true, 48) => {
                let down = match (v.op(x), args) {
                    (Op::ShiftRight, &[_, by]) => v.known(by) == Some(8),
                    (Op::UnsignedField, &[_, by, n]) => (v.known(by), v.known(n)) == (Some(8), Some(24)),
                    _ => false,
                };
                if !down {
                    return Ok(None);
                }
                return Ok(self.ask(owner, Hit::Geometry));
            }
            (false, 48) => Hit::InstanceId,
            (false, 52) => Hit::Contribution,
            _ => return Ok(None),
        };
        let low = match (v.op(x), args) {
            (Op::And, _) => v.with_constant(x, Op::And).is_some_and(|x| x.1 <= 0xFF_FFFF),
            (Op::ShiftLeft, &[a, by]) => raw(a).is_some() && v.known(by).is_some_and(|k| (8..32).contains(&k)),
            (Op::UnsignedField | Op::SignedField, &[_, at, n]) => {
                v.known(at).zip(v.known(n)).is_some_and(|(at, n)| n > 0 && at + n <= 24)
            }
            _ => false,
        };
        if !low {
            return Ok(None);
        }
        let Some(got) = self.ask(owner, hit) else { return Ok(None) };
        if v.op(x) == Op::And && v.with_constant(x, Op::And).is_some_and(|x| x.1 == 0xFF_FFFF) {
            return Ok(Some(got));
        }
        let mut new = vec![];
        for &a in args {
            if raw(a).is_some() {
                new.push(got);
            } else if v.known(a).is_some() {
                new.push(a);
            } else {
                return Ok(None);
            }
        }
        Ok(Some(self.push(v.op(x), v.def(x).ty, &new)))
    }

    /// The node a word of the structure is read from: whose hit, whether it is
    /// the triangle's, and how far in.
    pub(super) fn node_place(&mut self, raw: Value) -> Option<(Owner, bool, i32)> {
        let v = self.v;
        let r = v.d.rays.raw[&raw];
        self.place_of(v.place(r.low)?, r.at)
    }

    fn place_of(&mut self, p: Place, more: i32) -> Option<(Owner, bool, i32)> {
        let v = self.v;
        let at = p.at as i32 + more;
        let one = self.pointer(p.node?).filter(|&(k, which)| match p.base {
            Base::Scene(s) => v.d.rays.words.get(&s).is_some_and(|w| w.resource == self.walks[k].scene.resource),
            Base::Part(word) => self.of_instance(word, k, which),
            Base::Either => false,
        });
        let owner = match one {
            Some((k, which)) => Owner::Walk(k, which),
            None => Owner::Several(self.state(&p)?),
        };
        Some((owner, matches!(p.base, Base::Part(_)), at))
    }

    /// `hit` of the owner's hit.
    pub(super) fn ask(&mut self, owner: Owner, hit: Hit) -> Option<Value> {
        match owner {
            Owner::Walk(k, which) => Some(self.hit(k, which, hit)),
            Owner::Several(state) => self.merged(state, hit),
        }
    }

    /// Whether `word` holds the start of the structure the hit's instance has.
    pub(super) fn of_instance(&mut self, word: Value, k: usize, which: Which) -> bool {
        let v = self.v;
        let all = v.sources(word, true, &|_| false);
        !all.is_empty()
            && all.iter().all(|x| {
                let Some(r) = v.d.rays.raw.get(x) else { return false };
                let Some(p) = v.place(r.low) else { return false };
                let own = p.node.and_then(|n| self.pointer(n)) == Some((k, which));
                own && matches!(p.base, Base::Scene(_)) && p.at as i32 + r.at == 60
            })
    }

    /// The word by which a structure with small numbers for its points says how
    /// far they were made smaller. A query answers with the points as they were:
    /// for its reader they are not small.
    fn is_scale(&self, raw: Value) -> bool {
        let v = self.v;
        let place = |x: Value| v.d.rays.raw.get(&x).and_then(|r| Some((v.place(r.low)?, r.at)));
        let Some((Place { base: Base::Part(word), node: None, at, typed: false, .. }, more)) = place(raw) else { return false };
        let all = v.sources(word, true, &|_| false);
        let starts = |x: &Value| {
            place(*x).is_some_and(|(p, more)| !matches!(p.base, Base::Part(_)) && p.node.is_some() && p.at as i32 + more == 60)
        };
        at as i32 + more == 60 && !all.is_empty() && all.iter().all(starts)
    }

    /// Words that are one number of the hit each.
    pub(super) fn node_word(&mut self, raw: Value) -> Option<(Owner, Hit)> {
        let v = self.v;
        let r = v.d.rays.raw[&raw];
        let p = v.any_place(r.low)?;
        let (owner, leaf, at) = self.place_of(p, r.at)?;
        if let (Some(point), Some(node)) = (p.point, p.node) {
            let axis = u8::try_from(at / 4).ok().filter(|&n| leaf && n < 3)?;
            return Some((owner, Hit::Corner { corner: corner(v, point, node)?, axis }));
        }
        if p.typed {
            return (leaf && at == 52).then_some((owner, Hit::Primitive));
        }
        let n = u8::try_from(at / 4).ok()?;
        let hit = match (leaf, at) {
            (false, 0..48) => Hit::ObjectToWorld { row: n / 4, column: n % 4 },
            (false, 64..76) => Hit::WorldToObject { row: n - 16, column: 3 },
            (false, 112) => Hit::InstanceIndex,
            (false, 76..112) => Hit::WorldToObject { row: (n - 19) / 3, column: (n - 19) % 3 },
            _ => return None,
        };
        Some((owner, hit))
    }
}
