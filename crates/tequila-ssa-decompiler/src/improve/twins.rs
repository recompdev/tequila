//! A piece that two arms end with alike, once behind them.
//!
//! The console compiler writes what follows `a || b` again for each way to it.
//! Lanes that come by different ways then run the piece one after the other,
//! and its reads twice. Here the piece stands behind the arms, with a join for
//! each value the ways bring, and a flag where a way may miss it.
//!
//! Alike are lines with the same operation on the same resource through the
//! same sampler, behind the same questions. Only pure lines, reads and the
//! stores at the end move, and none past a barrier, a kill, or a write to what
//! it reads. A read that all lanes make together, and one that looks at its
//! quad, moves only where its operands are the same in both arms.

pub(super) mod map;
mod put;

use crate::hash::{Map as HashMap, Set as HashSet};

use crate::clean::{Access, Body, Class, Clean, Join, Level, Loop, Op, Stmt, Value, What, each_line};
use crate::dead::dead;
use crate::uniform::uniform;
use map::{At, Does, Map, User, ends};

pub(super) fn twins(p: &mut Clean) -> bool {
    let mut changed = false;
    while let Some(piece) = find(p) {
        piece.join(p);
        while dead(p) {}
        uniform(p);
        changed = true;
    }
    changed
}

/// The access with no values in it: what it does, not where.
fn form(a: &Access) -> Access {
    let mut a = *a;
    a.each_value_mut(|v| *v = Value::NONE);
    a
}

/// A read worth a join: one the lanes do each for itself, of no constant.
fn worth(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let Op::Access(a) = d.op else { return false };
    let a = p.access(a);
    let on = a.on.is_some_and(|on| p.resources[on.resource.0 as usize].class != Class::Constants);
    on && !d.uniform && matches!(a.what, What::Load { .. } | What::Sample { .. } | What::Gather { .. } | What::Lod { .. })
}

/// The operands of a line, those of its access behind them.
fn args(p: &Clean, v: Value) -> Vec<Value> {
    let mut out = vec![];
    p.each_arg(v, |a| out.push(a));
    out
}

/// The most lines that are written again rather than brought by a join.
const AGAIN: u32 = 8;

/// Whether `v` and `w` are the same by a few lines without a look at memory
/// that may change.
fn same(p: &Clean, v: Value, w: Value) -> bool {
    same_by(p, v, w, &mut { AGAIN })
}

fn same_by(p: &Clean, v: Value, w: Value, left: &mut u32) -> bool {
    if v == w {
        return true;
    }
    let (d, e) = (p.def(v), p.def(w));
    if (d.ty, d.precise) != (e.ty, e.precise) {
        return false;
    }
    let alike = match (d.op, e.op) {
        (Op::Constant(x), Op::Constant(y)) => return x == y,
        (Op::Input(x), Op::Input(y)) => return x == y,
        (Op::Access(x), Op::Access(y)) => {
            let (x, y) = (p.access(x), p.access(y));
            let constant = x.on.is_some_and(|on| p.resources[on.resource.0 as usize].class == Class::Constants);
            constant && matches!(x.what, What::Load { .. }) && form(x) == form(y)
        }
        (x, y) => x == y && x.pure(),
    };
    if !alike || *left == 0 {
        return false;
    }
    *left -= 1;
    if let Op::Access(_) = d.op {
        let (x, y) = (args(p, v), args(p, w));
        return x.len() == y.len() && x.into_iter().zip(y).all(|(x, y)| same_by(p, x, y, left));
    }
    let as_many = d.args.iter().zip(&e.args).all(|(&x, &y)| (x == Value::NONE) == (y == Value::NONE));
    as_many && d.args.iter().zip(&e.args).all(|(&x, &y)| x == Value::NONE || same_by(p, x, y, left))
}

/// The forms of what a body reads.
fn forms(p: &Clean, b: Body) -> Vec<Access> {
    let mut out = vec![];
    each_line(p, b, &mut |s| {
        if let Stmt::Let(v) = s
            && worth(p, v)
            && let Op::Access(a) = p.def(v).op
        {
            out.push(form(p.access(a)));
        }
    });
    out
}

/// The bodies of a line.
fn within(s: Stmt) -> impl Iterator<Item = Body> {
    let (a, b) = match s {
        Stmt::If { then, other, .. } => (Some(then), Some(other)),
        Stmt::Loop { body, .. } => (Some(body), None),
        _ => (None, None),
    };
    a.into_iter().chain(b)
}

/// The lines in `b` that end a turn or a loop, each with its body.
fn leaves(p: &Clean, b: Body) -> Vec<(Body, Stmt)> {
    let mut out = vec![];
    for &s in p.body(b) {
        if matches!(s, Stmt::Break(_) | Stmt::Continue(_)) {
            out.push((b, s));
        }
        within(s).for_each(|b| out.extend(leaves(p, b)));
    }
    out
}

/// What is asked of a body again and again while a piece is looked for: the
/// program does not change meanwhile, so each answer is made once.
struct Bodies<'a> {
    p: &'a Clean,
    forms: Vec<Option<Vec<Access>>>,
    does: Vec<Option<Does>>,
}

impl<'a> Bodies<'a> {
    fn new(p: &'a Clean) -> Self {
        Bodies { p, forms: vec![None; p.bodies.len()], does: (0..p.bodies.len()).map(|_| None).collect() }
    }

    fn forms(&mut self, b: Body) -> &[Access] {
        self.forms[b.0 as usize].get_or_insert_with(|| forms(self.p, b))
    }

    /// Whether two bodies read something in the same form.
    fn meet(&mut self, a: Body, b: Body) -> bool {
        self.forms(a);
        self.forms(b);
        let of = |b: Body| self.forms[b.0 as usize].as_deref().unwrap_or_default();
        let first = of(a);
        !first.is_empty() && of(b).iter().any(|f| first.contains(f))
    }

    fn does(&mut self, a: Body, b: Body) -> (&Does, &Does) {
        for b in [a, b] {
            self.does[b.0 as usize].get_or_insert_with(|| Does::of(self.p, b));
        }
        let of = |b: Body| self.does[b.0 as usize].as_ref().expect("made above");
        (of(a), of(b))
    }
}

type Twins = HashMap<Value, Vec<Value>>;

/// Two pieces, line by line.
struct Piece {
    m: Map,
    /// The `if` whose arms have them, and the bodies they end.
    split: At,
    a: Body,
    b: Body,
    /// Each value of the first with its twins, and back: one piece may ask
    /// again for what the other has at hand.
    of: Twins,
    back: Twins,
    /// The `if`s and the loops of the first, each with its twin, and back.
    rounds: HashMap<At, At>,
    rounds_back: HashMap<At, At>,
    loops: HashMap<Loop, Loop>,
    /// Joins that only the pieces know.
    own: HashMap<Join, Join>,
    own_back: HashMap<Join, Join>,
    /// Joins that both fill for what follows.
    out: HashSet<Join>,
    acts: Vec<(Value, Value)>,
    todo: Vec<(Value, Value)>,
}

/// The largest piece of the first `if` that has one.
fn find(p: &Clean) -> Option<Piece> {
    // Most programs have none: no read has a twin in form.
    let all = forms(p, p.main);
    if !all.iter().enumerate().any(|(n, f)| all[..n].contains(f)) {
        return None;
    }
    let mut m = Map::new(p);
    let mut bodies = Bodies::new(p);
    for split in std::mem::take(&mut m.ifs) {
        let Stmt::If { when, then, other } = p.body(split.0)[split.1] else { unreachable!() };
        if p.def(when).uniform || !bodies.meet(then, other) {
            continue;
        }
        let round = [Does::of(p, then), Does::of(p, other)];
        if round.iter().any(|d| d.holds) {
            continue;
        }
        let (mut firsts, mut seconds) = (vec![], vec![]);
        ends(p, then, &mut firsts);
        ends(p, other, &mut seconds);
        let mut best: Option<((usize, usize), Piece)> = None;
        for &a in &firsts {
            for &b in &seconds {
                if !bodies.meet(a, b) {
                    continue;
                }
                let mut piece = Piece::new(m, split, a, b);
                let (first, second) = bodies.does(a, b);
                piece.fill(p, &round, first, second);
                m = std::mem::take(&mut piece.m);
                let reads = piece.of.keys().filter(|&&v| worth(p, v)).count();
                let size = (reads, piece.of.len());
                if reads > 0 && best.as_ref().is_none_or(|(of, _)| size > *of) {
                    best = Some((size, piece));
                }
            }
        }
        if let Some((_, piece)) = best {
            return Some(Piece { m, ..piece });
        }
    }
    None
}

impl Piece {
    fn new(m: Map, split: At, a: Body, b: Body) -> Piece {
        Piece {
            m,
            split,
            a,
            b,
            of: HashMap::default(),
            back: HashMap::default(),
            rounds: HashMap::default(),
            rounds_back: HashMap::default(),
            loops: HashMap::default(),
            own: HashMap::default(),
            own_back: HashMap::default(),
            out: HashSet::default(),
            acts: vec![],
            todo: vec![],
        }
    }

    /// Finds the twins from what the two leave behind up to where they differ.
    fn fill(&mut self, p: &Clean, round: &[Does; 2], first: &Does, second: &Does) {
        if first.leaves || second.leaves || first.asks || second.asks {
            return;
        }
        for (&v, &w) in first.acts.iter().rev().zip(second.acts.iter().rev()) {
            if !self.act(p, v, w, round) {
                break;
            }
        }
        let (mut x, mut y) = (vec![], vec![]);
        for j in self.m.filled_in(self.a) {
            x.clear();
            y.clear();
            x.extend(self.m.sets_in(j, self.a));
            y.extend(self.m.sets_in(j, self.b));
            let read = |b: Body| self.m.reads[j.0 as usize].iter().any(|&v| self.m.made_in(v, b));
            if x.is_empty() || x.len() != y.len() || read(self.a) || read(self.b) {
                continue;
            }
            if x.iter().zip(&y).all(|(x, y)| self.level(p, x.0, y.0)) {
                self.out.insert(j);
                self.todo.extend(x.iter().zip(&y).map(|(x, y)| (x.1, y.1)));
            }
        }
        while let Some((v, w)) = self.todo.pop() {
            self.pair(p, v, w);
        }
        while self.settle(p, round) {}
        // The ends of a loop that stays do too.
        let gone = |at: &At, to: &At| self.goes(p, *at, &|s| self.moves_first(s)) && self.goes(p, *to, &|s| self.moves_second(s));
        let stay: Vec<(At, At)> = self.rounds.iter().filter(|(at, to)| !gone(at, to)).map(|(&at, &to)| (at, to)).collect();
        for (at, to) in stay {
            if let Stmt::Loop { name, .. } = p.body(at.0)[at.1] {
                self.rounds.remove(&at);
                self.rounds_back.remove(&to);
                self.loops.remove(&name);
            }
        }
    }

    /// A store or an output that both do last.
    fn act(&mut self, p: &Clean, v: Value, w: Value, round: &[Does; 2]) -> bool {
        let (d, e) = (p.def(v), p.def(w));
        let alike = match (d.op, e.op) {
            (Op::Access(x), Op::Access(y)) => {
                let (x, y) = (p.access(x), p.access(y));
                let on = x.on.map(|on| on.resource);
                matches!(x.what, What::Store { .. }) && form(x) == form(y) && !round.iter().any(|d| d.read.contains(&on))
            }
            (x, y) => x == y && matches!(x, Op::Output(_)),
        };
        let homes = (self.m.home[v.0 as usize], self.m.home[w.0 as usize]);
        let (Some(x), Some(y)) = homes else { return false };
        if !alike || d.ty != e.ty || !self.level(p, x, y) {
            return false;
        }
        self.acts.push((v, w));
        self.todo.extend(args(p, v).into_iter().zip(args(p, w)));
        true
    }

    /// Whether a lane comes to `x` of the first piece by the questions it comes
    /// to `y` of the second by.
    fn level(&mut self, p: &Clean, x: Body, y: Body) -> bool {
        if x == self.a || y == self.b {
            return x == self.a && y == self.b;
        }
        let (Some(at), Some(to)) = (self.m.round[x.0 as usize], self.m.round[y.0 as usize]) else { return false };
        if let Some(known) = self.known(at, to) {
            return known && self.arm(p, at, x) == self.arm(p, to, y);
        }
        if self.arm(p, at, x) != self.arm(p, to, y) || !self.level(p, at.0, to.0) {
            return false;
        }
        match (p.body(at.0)[at.1], p.body(to.0)[to.1]) {
            (Stmt::If { when: v, .. }, Stmt::If { when: w, .. }) => {
                if !same(p, v, w) && !self.pair(p, v, w) {
                    return false;
                }
                // The question may have been asked on the way.
                if let Some(known) = self.known(at, to) {
                    return known;
                }
                self.rounds.insert(at, to);
                self.rounds_back.insert(to, at);
                true
            }
            (Stmt::Loop { name: j, .. }, Stmt::Loop { name: k, .. }) => {
                self.rounds.insert(at, to);
                self.rounds_back.insert(to, at);
                self.loops.insert(j, k);
                let (first, second) = (leaves(p, x), leaves(p, y));
                let alike = |s: Stmt, t: Stmt| match (s, t) {
                    (Stmt::Break(j), Stmt::Break(k)) | (Stmt::Continue(j), Stmt::Continue(k)) => (j, k),
                    _ => (j, Loop(u32::MAX)),
                };
                let ends = first.len() == second.len()
                    && first.iter().zip(&second).all(|(s, t)| {
                        let (j, k) = alike(s.1, t.1);
                        self.level(p, s.0, t.0) && self.loops.get(&j) == Some(&k)
                    });
                if !ends {
                    self.rounds.remove(&at);
                    self.rounds_back.remove(&to);
                    self.loops.remove(&j);
                }
                ends
            }
            _ => false,
        }
    }

    /// Whether two `if`s or loops are twins, where one of them has one.
    fn known(&self, at: At, to: At) -> Option<bool> {
        let some = self.rounds.contains_key(&at) || self.rounds_back.contains_key(&to);
        some.then(|| self.rounds.get(&at) == Some(&to))
    }

    /// Whether `b` is what the line runs where its question holds, or in turns.
    fn arm(&self, p: &Clean, at: At, b: Body) -> Option<bool> {
        match p.body(at.0)[at.1] {
            Stmt::If { then, .. } => Some(then == b),
            _ => None,
        }
    }

    /// Whether `v` and `w` do the same with operands of their own, which are
    /// looked at later.
    fn pair(&mut self, p: &Clean, v: Value, w: Value) -> bool {
        if self.twins(v, w) {
            return true;
        }
        if !self.m.made_in(v, self.a) || !self.m.made_in(w, self.b) {
            return false;
        }
        let (d, e) = (p.def(v), p.def(w));
        if (d.ty, d.precise) != (e.ty, e.precise) {
            return false;
        }
        let alike = match (d.op, e.op) {
            (Op::Join(j), Op::Join(k)) => self.joins(p, j, k),
            (Op::Access(x), Op::Access(y)) => {
                let (x, y) = (p.access(x), p.access(y));
                !x.acts() && x.on.is_some() && form(x) == form(y)
            }
            (x, y) => x == y && x.pure(),
        };
        let homes = (self.m.home[v.0 as usize], self.m.home[w.0 as usize]);
        let (Some(x), Some(y)) = homes else { return false };
        if !alike || !self.level(p, x, y) {
            return false;
        }
        if self.twins(v, w) {
            return true;
        }
        self.of.entry(v).or_default().push(w);
        self.back.entry(w).or_default().push(v);
        self.todo.extend(args(p, v).into_iter().zip(args(p, w)));
        true
    }

    fn twins(&self, v: Value, w: Value) -> bool {
        self.of.get(&v).is_some_and(|to| to.contains(&w))
    }

    /// Whether each of two joins is filled in its own piece alone, in the same
    /// places.
    fn joins(&mut self, p: &Clean, j: Join, k: Join) -> bool {
        if self.own.contains_key(&j) || self.own_back.contains_key(&k) {
            return self.own.get(&j) == Some(&k);
        }
        let (x, y) = (self.m.sets[j.0 as usize].clone(), self.m.sets[k.0 as usize].clone());
        let within = |x: &[(Body, Value)], b: Body| x.iter().all(|s| self.m.inside(s.0, b));
        if j == k || x.len() != y.len() || !within(&x, self.a) || !within(&y, self.b) {
            return false;
        }
        // Known before its ways are looked at: they may hang on it.
        self.own.insert(j, k);
        self.own_back.insert(k, j);
        if !x.iter().zip(&y).all(|(x, y)| self.level(p, x.0, y.0)) {
            self.own.remove(&j);
            self.own_back.remove(&k);
            return false;
        }
        self.todo.extend(x.iter().zip(&y).map(|(x, y)| (x.1, y.1)));
        true
    }

    /// Whether an operand is the same in both pieces wherever it stands in the
    /// end.
    fn steady(&self, p: &Clean, v: Value, w: Value, left: &mut u32) -> bool {
        if same(p, v, w) {
            return true;
        }
        if *left == 0 || !self.twins(v, w) || matches!(p.def(v).op, Op::Join(_)) {
            return false;
        }
        *left -= 1;
        args(p, v).into_iter().zip(args(p, w)).all(|(v, w)| self.steady(p, v, w, left))
    }

    /// Whether the operands of the twins `v` and `w` let them be one line.
    fn fits(&self, p: &Clean, v: Value, w: Value, round: &[Does; 2]) -> bool {
        let (Op::Access(x), Op::Access(y)) = (p.def(v).op, p.def(w).op) else { return true };
        let (x, y) = (p.access(x), p.access(y));
        if round.iter().any(|d| d.written.contains(&x.on.map(|on| on.resource))) {
            return false;
        }
        let steady = |v, w| self.steady(p, v, w, &mut 64);
        let quad = matches!(x.what, What::Lod { .. })
            || x.sampling().is_some_and(|how| matches!(how.level, Level::Implicit | Level::Bias(_)));
        if quad || p.def(v).uniform || p.def(w).uniform {
            return args(p, v).into_iter().zip(args(p, w)).all(|(v, w)| steady(v, w));
        }
        let which = |a: &Access| a.bindings().map(|b| b.index).collect::<Vec<_>>();
        which(x).into_iter().zip(which(y)).all(|i| if let (Some(v), Some(w)) = i { steady(v, w) } else { true })
    }

    /// Whether all lines of an `if` or a loop of one piece go.
    fn goes(&self, p: &Clean, at: At, moves: &dyn Fn(Stmt) -> bool) -> bool {
        within(p.body(at.0)[at.1]).all(|b| {
            let mut lines = p.body(b).iter().enumerate();
            lines.all(|(i, &s)| moves(s) || within(s).next().is_some() && self.goes(p, (b, i), moves))
        })
    }

    fn moves_first(&self, s: Stmt) -> bool {
        match s {
            Stmt::Let(v) => self.of.contains_key(&v),
            Stmt::Do(v) => self.acts.iter().any(|a| a.0 == v),
            Stmt::Set(j, _) => self.out.contains(&j) || self.own.contains_key(&j),
            Stmt::Break(l) | Stmt::Continue(l) => self.loops.contains_key(&l),
            _ => false,
        }
    }

    fn moves_second(&self, s: Stmt) -> bool {
        match s {
            Stmt::Let(v) => self.back.contains_key(&v),
            Stmt::Do(v) => self.acts.iter().any(|a| a.1 == v),
            Stmt::Set(j, _) => self.out.contains(&j) || self.own_back.contains_key(&j),
            Stmt::Break(l) | Stmt::Continue(l) => self.loops.values().any(|&k| k == l),
            _ => false,
        }
    }

    /// Leaves out what another line still needs where it was; whether there was
    /// something. Asked until all that is left can go.
    fn settle(&mut self, p: &Clean, round: &[Does; 2]) -> bool {
        let first = |s| self.moves_first(s);
        let second = |s| self.moves_second(s);
        let pairs = self.rounds.iter().filter(|&(&at, &to)| self.goes(p, at, &first) && self.goes(p, to, &second));
        let gone: HashSet<At> = pairs.flat_map(|(&at, &to)| [at, to]).collect();
        let free = |v: Value, moves: &dyn Fn(Stmt) -> bool| {
            self.m.users(v).all(|u| match u {
                User::Line(u) => moves(Stmt::Let(u)) || moves(Stmt::Do(u)),
                User::Set(j) => moves(Stmt::Set(j, v)),
                User::When(at) => gone.contains(&at),
            })
        };
        // A loop goes whole or not at all.
        let held = |b: Body| {
            let ends = |b: Body| b == self.a || b == self.b;
            let up = std::iter::successors(Some(b), |&b| if ends(b) { None } else { self.m.round[b.0 as usize].map(|at| at.0) });
            let mut round = up.filter(|&b| !ends(b)).filter_map(|b| self.m.round[b.0 as usize]);
            round.any(|at| matches!(p.body(at.0)[at.1], Stmt::Loop { .. }) && !gone.contains(&at))
        };
        let home = |v: Value| self.m.home[v.0 as usize].expect("a line");
        let stays = |v, w| !free(v, &first) || !free(w, &second) || held(home(v)) || !self.fits(p, v, w, round) || self.dear(p, v, w);
        let mut bad: HashSet<Value> = self.of.iter().filter(|&(&v, w)| w.iter().any(|&w| stays(v, w))).map(|(&v, _)| v).collect();
        // A line that one of the two needs with another partner.
        let mut met: Vec<(Value, Value)> = vec![];
        for (&v, w) in &self.of {
            for (n, &w) in w.iter().enumerate() {
                let with: Vec<_> = args(p, v).into_iter().zip(args(p, w)).collect();
                // One line for several: what the ways bring is for one of them.
                if n > 0 && !with.iter().all(|&(x, y)| self.twins(x, y) || same(p, x, y)) {
                    bad.insert(v);
                }
                met.extend(with);
            }
        }
        for &(v, w) in &self.acts {
            met.extend(args(p, v).into_iter().zip(args(p, w)));
        }
        for (&j, &k) in self.out.iter().map(|j| (j, j)).chain(&self.own) {
            met.extend(self.filled(j, k));
        }
        for (v, w) in met {
            if !self.twins(v, w) {
                bad.extend(self.of.contains_key(&v).then_some(v));
                bad.extend(self.back.get(&w).into_iter().flatten());
            }
        }
        let read = |j: Join, moves: &Twins| self.m.reads[j.0 as usize].iter().all(|v| moves.contains_key(v));
        let loose = |j: Join| self.m.sets[j.0 as usize].iter().any(|s| held(s.0));
        let lost = self.own.iter().filter(|&(&j, &k)| !read(j, &self.of) || !read(k, &self.back) || loose(j));
        let lost: Vec<(Join, Join)> = lost.map(|(&j, &k)| (j, k)).collect();
        // What only the arms make is filled there.
        let idle = |j: &&Join| {
            let of = |b: Body| self.m.sets_in(**j, b);
            of(self.a).chain(of(self.b)).any(|s| held(s.0)) || !of(self.a).any(|s| self.of.contains_key(&s.1))
        };
        let idle: Vec<Join> = self.out.iter().filter(idle).copied().collect();
        for (j, _) in &lost {
            bad.extend(self.m.reads[j.0 as usize].iter().filter(|v| self.of.contains_key(v)));
        }
        let acts = self.acts.iter().position(|a| held(home(a.0))).unwrap_or(self.acts.len());
        let changed = !(bad.is_empty() && lost.is_empty() && idle.is_empty() && acts == self.acts.len());
        self.acts.truncate(acts);
        for v in bad {
            for w in self.of.remove(&v).into_iter().flatten() {
                if let Some(to) = self.back.get_mut(&w) {
                    to.retain(|&to| to != v);
                    if to.is_empty() {
                        self.back.remove(&w);
                    }
                }
            }
        }
        for (j, k) in lost {
            self.own.remove(&j);
            self.own_back.remove(&k);
        }
        for j in idle {
            self.out.remove(&j);
        }
        changed
    }

    /// The values `j` of the first and `k` of the second are filled with, each
    /// with its twin.
    fn filled(&self, j: Join, k: Join) -> Vec<(Value, Value)> {
        let (x, y) = (self.m.sets_in(j, self.a), self.m.sets_in(k, self.b));
        x.zip(y).map(|(x, y)| (x.1, y.1)).collect()
    }

    /// Whether a line would cost more joins than the one its value needs.
    fn dear(&self, p: &Clean, v: Value, w: Value) -> bool {
        // In an `if` a line that stays holds the question, and what it hangs on.
        if !p.def(v).op.pure() || self.m.home[v.0 as usize] != Some(self.a) {
            return false;
        }
        let (x, y) = (args(p, v), args(p, w));
        if x.iter().any(|x| self.of.contains_key(x)) {
            return false;
        }
        let joins: HashSet<_> = x.into_iter().zip(y).filter(|&(x, y)| !same(p, x, y)).collect();
        joins.len() > 1
    }
}

#[cfg(test)]
#[path = "twins_tests.rs"]
mod tests;
