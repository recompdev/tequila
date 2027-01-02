//! Which values are the same in every lane of the wave: one question asked
//! once. A whole-wave question about such a value is no question.

use crate::hash::Set as HashSet;

use crate::clean::{Body, Class, Clean, Def, Input, Join, Level, Loop, Op, Stmt, Value, What};
use crate::edit::replace;
use crate::hash::Map;
use crate::together::goes;

pub fn uniform(p: &mut Clean) -> bool {
    let same = find(p);
    let mut changed = false;
    for (d, &s) in p.values.iter_mut().zip(&same) {
        changed |= d.uniform != s;
        d.uniform = s;
    }
    changed
}

/// The descriptors of a read that moved to where more lanes make it: what the
/// lanes of an arm have alike, those of more may not.
pub(crate) fn for_all(p: &mut Clean, v: Value) {
    let Op::Access(id) = p.def(v).op else { unreachable!() };
    let mut a = *p.access(id);
    let sampler = match &mut a.what {
        What::Sample { how, .. } | What::Gather { how, .. } => Some(&mut how.sampler),
        _ => None,
    };
    for on in a.on.iter_mut().chain(sampler) {
        on.per_lane |= on.index.is_some_and(|i| !p.def(i).uniform);
    }
    p.accesses[id.0 as usize] = a;
}

/// `any lane has c`, `the first lane's c` and `c of the partner in the quad`,
/// where all have the same. A partner that is elsewhere answers with what it had,
/// and one that never had it leaves the asker its own: the same again.
pub fn asked(p: &mut Clean) -> bool {
    let of: Vec<Option<Value>> = p
        .values
        .iter()
        .map(|d| {
            let one = matches!(d.op, Op::AnyLane | Op::FirstLane | Op::LaneAt | Op::QuadSwizzle(_));
            (one && p.def(d.args[0]).uniform).then_some(d.args[0])
        })
        .collect();
    replace(p, |v| of.get(v.0 as usize).copied().flatten())
}

/// The value in the lane whose number is the first one's is the first lane's
/// value. `known` has the numbers the lanes that run here asked for: lanes may
/// leave in an inner body, and then another one is the first.
pub fn at_the_first(p: &mut Clean) -> bool {
    let mut changed = false;
    for lines in &p.bodies {
        let mut known = vec![];
        for s in lines {
            let Stmt::Let(v) = *s else {
                if !matches!(s, Stmt::Set(..) | Stmt::Do(_)) {
                    known.clear();
                }
                continue;
            };
            let d = p.values[v.0 as usize];
            match d.op {
                Op::FirstLane if p.values[d.args[0].0 as usize].op == Op::LaneIndex => known.push(v),
                Op::LaneAt if known.contains(&d.args[1]) => {
                    p.values[v.0 as usize] = Def { op: Op::FirstLane, args: [d.args[0], Value::NONE, Value::NONE, Value::NONE], ..d };
                    changed = true;
                }
                _ => {}
            }
        }
    }
    changed
}

/// Whether `v` is the same in every lane where all those `same` is asked of are.
/// A join is asked itself.
fn same_if(p: &Clean, v: Value, mut same: impl FnMut(Value) -> bool) -> bool {
    let d = p.def(v);
    let mut all = || {
        let mut all = true;
        p.each_arg(v, |a| all &= same(a));
        all
    };
    match d.op {
        Op::Input(i) => matches!(i, Input::GroupId(_) | Input::RootConstant { .. }),
        Op::Join(_) => same(v),
        Op::Access(a) => {
            let a = p.access(a);
            let read = a.on.is_some_and(|b| p.resources[b.resource.0 as usize].class != Class::Write);
            let from_quad = match a.what {
                What::Sample { how, .. } => matches!(how.level, Level::Implicit | Level::Bias(_)),
                What::Lod { .. } => true,
                _ => false,
            };
            (read || matches!(a.what, What::Size { .. })) && !from_quad && all()
        }
        Op::AnyLane | Op::CountLanes | Op::Ballot(_) | Op::FirstLane | Op::Reduce(_) => true,
        Op::LaneAt => same(d.args[1]),
        op => op.pure() && all(),
    }
}

/// Whether `v` is the same in every lane, from its operands alone: for a
/// program that has no text yet. `false` where that does not show. The operands
/// wait in a list: a chain of them may be as long as the program.
pub fn plainly(p: &Clean, v: Value) -> bool {
    let (mut seen, mut asked) = (HashSet::default(), vec![v]);
    while let Some(v) = asked.pop() {
        let same = |a| {
            asked.push(a);
            true
        };
        if seen.insert(v) && (matches!(p.def(v).op, Op::Join(_)) || !same_if(p, v, same)) {
            return false;
        }
    }
    true
}

/// What stands round a body.
#[derive(Clone, Copy)]
enum Round {
    Nothing,
    If(Body, Value),
    Loop(Body, Loop),
}

impl Round {
    fn up(self) -> Option<Body> {
        match self {
            Round::Nothing => None,
            Round::If(up, _) | Round::Loop(up, _) => Some(up),
        }
    }
}

/// A line that reads a join.
struct Read {
    v: Value,
    /// The bodies round it, and of each whether the join may still have what an
    /// earlier turn of a loop round that body left in it.
    around: Vec<(Body, bool)>,
}

/// The first line of each body behind which no lane comes without having filled
/// a join.
struct Fills {
    /// The joins that a line of the body fills.
    joins: Vec<Vec<Join>>,
    first: Map<(Body, Join), usize>,
    /// The first line that does so for every join: no lane comes behind it.
    all: Vec<Option<usize>>,
    done: Vec<bool>,
}

struct Find<'a> {
    p: &'a Clean,
    round: Vec<Round>,
    /// The line each body belongs to, in the body round it.
    line: Vec<usize>,
    fills: Fills,
    same: Vec<bool>,
}

fn find(p: &Clean) -> Vec<bool> {
    let mut round = vec![Round::Nothing; p.bodies.len()];
    let mut line = vec![0; p.bodies.len()];
    let (mut sets, mut reads) = (vec![vec![]; p.joins.len()], vec![vec![]; p.joins.len()]);
    for (b, lines) in p.bodies.iter().enumerate() {
        let b = Body(b as u32);
        for (at, s) in lines.iter().enumerate() {
            match *s {
                Stmt::If { when, then, other } => {
                    for arm in [then, other] {
                        (round[arm.0 as usize], line[arm.0 as usize]) = (Round::If(b, when), at);
                    }
                }
                Stmt::Loop { name, body } => (round[body.0 as usize], line[body.0 as usize]) = (Round::Loop(b, name), at),
                Stmt::Set(j, v) => sets[j.0 as usize].push((b, v)),
                Stmt::Let(v) => {
                    if let Op::Join(j) = p.def(v).op {
                        reads[j.0 as usize].push((b, at, v));
                    }
                }
                _ => {}
            }
        }
    }
    let mut f = Find { p, round, line, fills: Fills::of(p), same: vec![true; p.values.len()] };
    let read = |(j, at): (usize, Vec<_>)| -> Vec<Read> {
        at.into_iter().map(|(b, at, v)| Read { v, around: f.around(b, at, Join(j as u32)) }).collect()
    };
    let reads: Vec<_> = reads.into_iter().enumerate().map(read).collect();
    // Everything is the same until something shows it is not.
    loop {
        let mut changed = false;
        for v in 0..p.values.len() {
            if f.same[v] && !f.value(Value(v as u32)) {
                (f.same[v], changed) = (false, true);
            }
        }
        let (leaves, skips) = f.apart();
        for j in 0..p.joins.len() {
            // Each read is asked alone: lanes that left a loop on different
            // turns differ after it, those still in it do not.
            for read in &reads[j] {
                let differs = |&(b, v): &(Body, Value)| !f.same[v.0 as usize] || f.differs(b, read, &leaves, &skips);
                if f.same[read.v.0 as usize] && sets[j].iter().any(differs) {
                    (f.same[read.v.0 as usize], changed) = (false, true);
                }
            }
        }
        if !changed {
            return f.same;
        }
    }
}

impl Find<'_> {
    fn value(&self, v: Value) -> bool {
        same_if(self.p, v, |v| self.same[v.0 as usize])
    }

    /// Per body of a loop: whether lanes leave it on different turns, and
    /// whether some skip the rest of a turn.
    fn apart(&self) -> (Vec<bool>, Vec<bool>) {
        let n = self.p.bodies.len();
        let (mut leaves, mut skips) = (vec![false; n], vec![false; n]);
        for (b, lines) in self.p.bodies.iter().enumerate() {
            for s in lines {
                let (to, again) = match *s {
                    Stmt::Break(l) => (Some(l), false),
                    Stmt::Continue(l) => (Some(l), true),
                    Stmt::Return | Stmt::Kill => (None, false),
                    _ => continue,
                };
                // Up to the loop it is about, or to the end.
                let (mut at, mut apart) = (b, false);
                loop {
                    match self.round[at] {
                        Round::Nothing => break,
                        Round::If(up, when) => {
                            apart |= !self.same[when.0 as usize];
                            at = up.0 as usize;
                        }
                        Round::Loop(up, name) => {
                            leaves[at] |= apart && !(again && Some(name) == to);
                            skips[at] |= apart && again && Some(name) == to;
                            if Some(name) == to {
                                break;
                            }
                            at = up.0 as usize;
                        }
                    }
                }
            }
        }
        (leaves, skips)
    }

    /// The bodies round line `line` of `at`, which reads `j`, for `Read`.
    fn around(&self, at: Body, mut line: usize, j: Join) -> Vec<(Body, bool)> {
        let (mut all, mut inner) = (Vec::<(Body, bool)>::new(), 0);
        // Whether `j` may have what it had at the start of the body.
        let mut kept = true;
        let mut at = Some(at);
        while let Some(b) = at {
            kept = kept && self.fills.first(b, j).is_none_or(|first| first >= line);
            if matches!(self.round[b.0 as usize], Round::Loop(..)) {
                // This is the innermost loop round those since the last one.
                all[inner..].iter_mut().for_each(|b| b.1 = kept);
                inner = all.len();
            }
            all.push((b, false));
            (at, line) = (self.round[b.0 as usize].up(), self.line[b.0 as usize]);
        }
        all
    }

    /// Whether lanes that come to `read` together may not all have come by `set`
    /// since the join was last filled. Those in one body came into it together, but
    /// not in the turns before of a loop round it.
    fn differs(&self, set: Body, read: &Read, leaves: &[bool], skips: &[bool]) -> bool {
        let mut at = Some(set);
        while let Some(b) = at {
            let together = read.around.contains(&(b, false));
            let n = b.0 as usize;
            let apart = match self.round[n] {
                Round::Nothing => false,
                Round::If(_, when) => !together && !self.same[when.0 as usize],
                Round::Loop(..) => skips[n] || !together && leaves[n],
            };
            if apart {
                return true;
            }
            at = self.round[n].up();
        }
        false
    }
}

impl Fills {
    fn of(p: &Clean) -> Fills {
        let n = p.bodies.len();
        let mut f = Fills { joins: vec![vec![]; n], first: Map::default(), all: vec![None; n], done: vec![false; n] };
        (0..n as u32).for_each(|b| f.body(p, Body(b)));
        f
    }

    /// The first line of `b` that fills `j`.
    fn first(&self, b: Body, j: Join) -> Option<usize> {
        let one = self.first.get(&(b, j)).copied();
        one.into_iter().chain(self.all[b.0 as usize]).min()
    }

    fn add(&mut self, b: Body, at: usize, j: Join) {
        if let std::collections::hash_map::Entry::Vacant(e) = self.first.entry((b, j)) {
            e.insert(at);
            self.joins[b.0 as usize].push(j);
        }
    }

    fn body(&mut self, p: &Clean, b: Body) {
        if std::mem::replace(&mut self.done[b.0 as usize], true) {
            return;
        }
        for (at, &s) in p.body(b).iter().enumerate() {
            match s {
                Stmt::Set(j, _) => self.add(b, at, j),
                // Who leaves in an arm does not come behind the `if`.
                Stmt::If { then, other, .. } => {
                    self.body(p, then);
                    self.body(p, other);
                    let ends = |s: &Stmt| matches!(s, Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return);
                    let [first, second] = [then, other].map(|b| self.all[b.0 as usize].is_some() || p.body(b).iter().any(ends));
                    if first && second {
                        self.all[b.0 as usize].get_or_insert(at);
                    }
                    for (arm, rest, all) in [(then, other, second), (other, then, first)] {
                        for n in 0..self.joins[arm.0 as usize].len() {
                            let j = self.joins[arm.0 as usize][n];
                            if all || self.first.contains_key(&(rest, j)) {
                                self.add(b, at, j);
                            }
                        }
                    }
                }
                // Its first turn runs up to the first line that may lead out.
                Stmt::Loop { body, .. } => {
                    self.body(p, body);
                    let lines = p.body(body);
                    let out = lines.iter().position(|&s| goes(p, s)).unwrap_or(lines.len());
                    if self.all[body.0 as usize].is_some_and(|all| all < out) {
                        self.all[b.0 as usize].get_or_insert(at);
                    }
                    for n in 0..self.joins[body.0 as usize].len() {
                        let j = self.joins[body.0 as usize][n];
                        if self.first[&(body, j)] < out {
                            self.add(b, at, j);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Build, whole};
    use crate::clean::{Address, Bound, Offset, Shape, Ty};
    use crate::run::{Memory, run};

    #[test]
    fn the_lane_of_the_first_number_is_the_first_lane() {
        for leaves in [false, true] {
            let mut b = Build::new([64, 1, 1]);
            let x = b.input(Input::GroupIndex, Ty::U32);
            let me = b.make(Op::LaneIndex, Ty::U32, &[]);
            let first = b.make(Op::FirstLane, Ty::U32, &[me]);
            if leaves {
                let when = b.less(x, me);
                b.choose(when, |b| b.line(Stmt::Return), |_| {});
            }
            let v = b.make(Op::LaneAt, Ty::U32, &[x, first]);
            let mut p = b.finish();
            assert_eq!(at_the_first(&mut p), !leaves);
            assert_eq!((p.def(v).op, p.def(v).args[0]), (if leaves { Op::LaneAt } else { Op::FirstLane }, x));
        }
    }

    #[test]
    fn what_all_lanes_have_the_partner_has() {
        for (input, same) in [(Input::GroupId(0), true), (Input::GroupIndex, false)] {
            let mut b = Build::new([64, 1, 1]);
            let (x, zero) = (b.input(input, Ty::U32), b.u32(0));
            let partner = b.make(Op::QuadSwizzle(177), Ty::U32, &[x]);
            let nothing = b.make(Op::QuadSwizzle(177), Ty::U32, &[zero]);
            let sum = b.make(Op::IntAdd, Ty::U32, &[partner, nothing]);
            // What is made of them alone is one for the wave as well.
            let first = b.make(Op::FirstLane, Ty::U32, &[sum]);
            let last = b.make(Op::Not, Ty::U32, &[first]);
            let mut p = b.finish();
            while uniform(&mut p) | asked(&mut p) {}
            assert_eq!(p.def(sum).args[..2], [if same { x } else { partner }, zero]);
            assert_eq!(p.def(last).args[0], if same { sum } else { first });
        }
    }

    #[test]
    fn a_long_chain_needs_no_deep_stack() {
        for (input, same) in [(Input::GroupId(0), true), (Input::GroupIndex, false)] {
            let mut b = Build::new([8, 8, 1]);
            let one = b.u32(1);
            let mut v = b.input(input, Ty::U32);
            for _ in 0..200_000 {
                v = b.make(Op::IntAdd, Ty::U32, &[v, one]);
            }
            let first = b.make(Op::FirstLane, Ty::U32, &[v]);
            let p = b.finish();
            let ask = move || [plainly(&p, v), plainly(&p, first)];
            let thread = std::thread::Builder::new().stack_size(64 << 10).spawn(ask).unwrap();
            assert_eq!(thread.join().unwrap(), [same, true]);
        }
    }

    #[test]
    fn a_join_differs_where_the_lanes_part() {
        for (input, same) in [(Input::GroupId(0), true), (Input::GroupIndex, false)] {
            let mut b = Build::new([8, 8, 1]);
            let (x, one) = (b.input(input, Ty::U32), b.u32(1));
            let j = b.join(one);
            let when = b.less(x, one);
            let two = b.u32(2);
            b.choose(when, |b| b.line(Stmt::Set(j, two)), |_| {});
            let v = b.read(j);
            let not = b.make(Op::Not, Ty::U32, &[v]);
            let p = b.finish();
            assert_eq!(find(&p)[not.0 as usize], same);
        }
    }

    #[test]
    fn a_count_is_no_longer_the_same_after_lanes_left_apart() {
        for (input, same) in [(Input::GroupId(0), true), (Input::GroupIndex, false)] {
            let mut b = Build::new([8, 8, 1]);
            let (most, one) = (b.input(input, Ty::U32), b.u32(1));
            let zero = b.u32(0);
            let j = b.join(zero);
            let mut inside = None;
            b.turns(|b, l| {
                let i = b.read(j);
                inside = Some(i);
                let more = b.less(i, most);
                b.choose(more, |_| {}, |b| b.line(Stmt::Break(l)));
                let next = b.make(Op::IntAdd, Ty::U32, &[i, one]);
                b.line(Stmt::Set(j, next));
            });
            let after = b.read(j);
            let p = b.finish();
            let found = find(&p);
            assert!(found[inside.unwrap().0 as usize]);
            assert_eq!(found[after.0 as usize], same);
        }
    }

    /// Four turns, which end for all as one, of what `f` does with their number.
    fn four_turns(b: &mut Build, f: impl FnOnce(&mut Build, Value)) {
        let [zero, one, four] = [0, 1, 4].map(|k| b.u32(k));
        let i = b.join(zero);
        b.turns(|b, l| {
            let n = b.read(i);
            let more = b.less(n, four);
            b.choose(more, |_| {}, |b| b.line(Stmt::Break(l)));
            f(b, n);
            let next = b.make(Op::IntAdd, Ty::U32, &[n, one]);
            b.line(Stmt::Set(i, next));
        });
    }

    #[test]
    fn lanes_that_come_into_an_arm_on_different_turns_bring_different_counts() {
        for (input, same) in [(Input::GroupId(0), true), (Input::GroupIndex, false)] {
            let mut b = Build::new([64, 1, 1]);
            let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
            let (x, lane) = (b.input(input, Ty::U32), b.input(Input::GroupIndex, Ty::U32));
            let [zero, one, two] = [0, 1, 2].map(|k| b.u32(k));
            let j = b.join(zero);
            let (mut count, mut first) = (zero, zero);
            four_turns(&mut b, |b, n| {
                let when = b.less(x, n);
                b.choose(
                    when,
                    |b| {
                        count = b.read(j);
                        first = b.make(Op::FirstLane, Ty::U32, &[count]);
                        let at = b.make(Op::ShiftLeft, Ty::U32, &[lane, two]);
                        b.store(whole(out), Address::Bytes(Offset { value: Some(at), fixed: 0 }), first);
                        let next = b.make(Op::IntAdd, Ty::U32, &[count, one]);
                        b.line(Stmt::Set(j, next));
                    },
                    |_| {},
                );
            });
            let mut p = b.finish();
            assert_eq!(find(&p)[count.0 as usize], same);
            let stored = |p: &Clean| {
                let mut m = Memory { buffers: vec![vec![0; 64]], ..Memory::default() };
                run(p, [1; 3], &mut m).unwrap();
                m.buffers.remove(0)
            };
            let before = stored(&p);
            // Lane 0 came in on turns 1 to 3, lane 1 on 2 and 3, lane 2 on 3.
            assert_eq!(before[..4], if same { [2; 4] } else { [2, 2, 2, 0] });
            uniform(&mut p);
            assert_eq!(asked(&mut p), same);
            assert_eq!(stored(&p), before);
        }
    }

    #[test]
    fn a_count_that_runs_on_through_an_inner_loop_differs_in_it() {
        for (input, again, same) in [
            (Input::GroupId(0), false, true),
            (Input::GroupIndex, false, false),
            // One that starts anew each time is the same for those still inside.
            (Input::GroupIndex, true, true),
        ] {
            let mut b = Build::new([64, 1, 1]);
            let (x, zero, one) = (b.input(input, Ty::U32), b.u32(0), b.u32(1));
            let j = b.join(zero);
            let mut count = zero;
            four_turns(&mut b, |b, _| {
                if again {
                    b.line(Stmt::Set(j, zero));
                }
                b.turns(|b, l| {
                    count = b.read(j);
                    let next = b.make(Op::IntAdd, Ty::U32, &[count, one]);
                    b.line(Stmt::Set(j, next));
                    let more = b.less(next, x);
                    b.choose(more, |_| {}, |b| b.line(Stmt::Break(l)));
                });
            });
            assert_eq!(find(&b.finish())[count.0 as usize], same);
        }
    }

    #[test]
    fn an_arm_sees_of_the_other_one_what_an_earlier_turn_left() {
        for (input, same) in [(Input::GroupId(0), true), (Input::GroupIndex, false)] {
            let mut b = Build::new([64, 1, 1]);
            let (x, word) = (b.input(input, Ty::U32), b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32));
            let zero = b.u32(0);
            let (mine, other) = (b.join(zero), b.join(zero));
            let mut seen = [[zero; 2]; 2];
            four_turns(&mut b, |b, n| {
                let (own, one) = (b.less(x, n), b.less(word, n));
                let [first, second] = &mut seen;
                let arm = |b: &mut Build, to: Join, left: Join| {
                    b.line(Stmt::Set(to, n));
                    [to, left].map(|j| b.read(j))
                };
                b.choose(own, |b| b.choose(one, |b| *first = arm(b, mine, other), |b| *second = arm(b, other, mine)), |_| {});
            });
            let found = find(&b.finish());
            for arm in seen {
                assert_eq!(arm.map(|v| found[v.0 as usize]), [true, same]);
            }
        }
    }

    /// The index is filled on all ways on which the question lets one read it. The
    /// question is one for the wave; of the index only its own lines are asked, so
    /// it is not, but where no lane comes by without filling it.
    #[test]
    fn what_a_way_does_not_fill_is_not_the_same_behind_it() {
        for (input, all, same) in [(Input::GroupId(0), false, true), (Input::GroupIndex, false, false), (Input::GroupIndex, true, true)] {
            let mut b = Build::new([64, 1, 1]);
            let (x, word) = (b.input(input, Ty::U32), b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32));
            let [zero, one] = [0, 1].map(|k| b.u32(k));
            let (index, go) = (b.join(zero), b.join(zero));
            let mut seen = [zero; 2];
            four_turns(&mut b, |b, n| {
                let (own, some) = (b.less(x, n), b.less(word, n));
                let inside = |b: &mut Build| {
                    let filled = |b: &mut Build| {
                        b.line(Stmt::Set(index, n));
                        b.line(Stmt::Set(go, one));
                    };
                    let not = |b: &mut Build| {
                        if all {
                            b.line(Stmt::Set(index, word));
                        }
                        b.line(Stmt::Set(go, zero));
                    };
                    b.choose(some, filled, not);
                    seen[0] = b.read(go);
                    let when = b.less(zero, seen[0]);
                    b.choose(when, |b| seen[1] = b.read(index), |_| {});
                };
                b.choose(own, inside, |_| {});
            });
            let found = find(&b.finish());
            assert_eq!(seen.map(|v| found[v.0 as usize]), [true, same]);
        }
    }
}
