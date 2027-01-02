//! Where the lines of a program stand, and who reads them.

use crate::hash::Set as HashSet;

use crate::clean::{Body, Clean, Join, Lanes, Loop, Op, ResourceId, Stmt, Value, What};

/// A line: its body and its number there.
pub(super) type At = (Body, usize);

#[derive(Clone, Copy)]
pub(super) enum User {
    Line(Value),
    Set(Join),
    When(At),
}

#[derive(Default)]
pub(super) struct Map {
    /// The body of each value's line.
    pub home: Vec<Option<Body>>,
    /// The line each body belongs to.
    pub round: Vec<Option<At>>,
    /// Numbered as they open and close: a body is inside another where its
    /// numbers are.
    span: Vec<(u32, u32)>,
    /// By value, those of one in the order of the lines.
    users: Vec<(Value, User)>,
    /// In the order of the lines.
    pub sets: Vec<Vec<(Body, Value)>>,
    pub reads: Vec<Vec<Value>>,
    pub ifs: Vec<At>,
    /// The bodies as they open: those inside one follow it.
    order: Vec<Body>,
    /// Where a body stands in that order, and where those inside it end.
    within: Vec<(usize, usize)>,
    /// The joins that the lines of each body fill.
    fills: Vec<Vec<Join>>,
}

impl Map {
    pub fn new(p: &Clean) -> Map {
        let mut m = Map {
            home: vec![None; p.values.len()],
            round: vec![None; p.bodies.len()],
            span: vec![(0, 0); p.bodies.len()],
            users: Vec::with_capacity(2 * p.values.len()),
            sets: vec![vec![]; p.joins.len()],
            reads: vec![vec![]; p.joins.len()],
            ifs: vec![],
            order: Vec::with_capacity(p.bodies.len()),
            within: vec![(0, 0); p.bodies.len()],
            fills: vec![vec![]; p.bodies.len()],
        };
        m.body(p, p.main, &mut 0);
        m.users.sort_by_key(|u| u.0);
        m
    }

    pub fn users(&self, v: Value) -> impl Iterator<Item = User> {
        let from = self.users.partition_point(|u| u.0 < v);
        self.users[from..].iter().take_while(move |u| u.0 == v).map(|u| u.1)
    }

    fn body(&mut self, p: &Clean, b: Body, n: &mut u32) {
        *n += 1;
        self.span[b.0 as usize].0 = *n;
        let first = self.order.len();
        self.order.push(b);
        for (i, &s) in p.body(b).iter().enumerate() {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    self.home[v.0 as usize] = Some(b);
                    if let Op::Join(j) = p.def(v).op {
                        self.reads[j.0 as usize].push(v);
                    }
                    p.each_arg(v, |a| self.users.push((a, User::Line(v))));
                }
                Stmt::Set(j, v) => {
                    self.sets[j.0 as usize].push((b, v));
                    self.fills[b.0 as usize].push(j);
                    self.users.push((v, User::Set(j)));
                }
                Stmt::If { when, then, other } => {
                    self.users.push((when, User::When((b, i))));
                    self.ifs.push((b, i));
                    for arm in [then, other] {
                        self.round[arm.0 as usize] = Some((b, i));
                        self.body(p, arm, n);
                    }
                }
                Stmt::Loop { body, .. } => {
                    self.round[body.0 as usize] = Some((b, i));
                    self.body(p, body, n);
                }
                _ => {}
            }
        }
        *n += 1;
        self.span[b.0 as usize].1 = *n;
        self.within[b.0 as usize] = (first, self.order.len());
    }

    pub fn inside(&self, b: Body, of: Body) -> bool {
        let (b, of) = (self.span[b.0 as usize], self.span[of.0 as usize]);
        of.0 <= b.0 && b.1 <= of.1
    }

    pub fn made_in(&self, v: Value, of: Body) -> bool {
        self.home[v.0 as usize].is_some_and(|b| self.inside(b, of))
    }

    /// The joins that a line in `b` fills, each once, in their order. Asked of
    /// the bodies in `b` and not of every join of the program: a piece is small.
    pub fn filled_in(&self, b: Body) -> Vec<Join> {
        let (first, end) = self.within[b.0 as usize];
        let mut all: Vec<Join> = self.order[first..end].iter().flat_map(|b| &self.fills[b.0 as usize]).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The lines in `b` that fill `j`.
    pub fn sets_in(&self, j: Join, b: Body) -> impl Iterator<Item = (Body, Value)> + '_ {
        self.sets[j.0 as usize].iter().copied().filter(move |s| self.inside(s.0, b))
    }
}

/// `b` and the bodies that end with it.
pub(super) fn ends(p: &Clean, b: Body, out: &mut Vec<Body>) {
    out.push(b);
    if let Some(&Stmt::If { then, other, .. }) = p.body(b).last() {
        ends(p, then, out);
        ends(p, other, out);
    }
}

/// What the lines of a body and of those in it do beside making values.
#[derive(Default)]
pub(in crate::improve) struct Does {
    /// `None`: group memory.
    pub written: HashSet<Option<ResourceId>>,
    pub read: HashSet<Option<ResourceId>>,
    /// In order, those with a result too.
    pub acts: Vec<Value>,
    /// Lanes leave it, not for the end of a loop in it.
    pub leaves: bool,
    /// It asks the other lanes of the wave: more or fewer of them, and the
    /// answer is another one.
    pub asks: bool,
    /// Nothing moves past what stands in it.
    pub holds: bool,
}

impl Does {
    pub fn of(p: &Clean, b: Body) -> Does {
        let mut d = Does::default();
        d.body(p, b, &mut vec![]);
        d
    }

    /// Of a loop: its own ends are not a way out.
    pub fn of_turns(p: &Clean, name: Loop, b: Body) -> Does {
        let mut d = Does::default();
        d.body(p, b, &mut vec![name]);
        d
    }

    fn body(&mut self, p: &Clean, b: Body, loops: &mut Vec<Loop>) {
        for &s in p.body(b) {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => self.line(p, v),
                Stmt::Set(..) => {}
                Stmt::If { then, other, .. } => {
                    self.body(p, then, loops);
                    self.body(p, other, loops);
                }
                Stmt::Loop { name, body } => {
                    loops.push(name);
                    self.body(p, body, loops);
                    loops.pop();
                }
                Stmt::Break(l) | Stmt::Continue(l) => self.leaves |= !loops.contains(&l),
                Stmt::Return => self.leaves = true,
                Stmt::Kill => self.holds = true,
            }
        }
    }

    fn line(&mut self, p: &Clean, v: Value) {
        self.asks |= p.def(v).op.lanes() == Some(Lanes::Wave);
        let act = match p.def(v).op {
            Op::Access(a) => {
                let a = p.access(a);
                let on = a.on.map(|on| on.resource);
                if a.writes() {
                    self.written.insert(on);
                }
                if !matches!(a.what, What::Store { .. } | What::Size { .. }) {
                    self.read.insert(on);
                }
                a.acts()
            }
            Op::GroupBarrier { .. } | Op::DeviceBarrier | Op::Emit | Op::Cut => {
                self.holds = true;
                true
            }
            op => op.info().effect,
        };
        if act {
            self.acts.push(v);
        }
    }
}
