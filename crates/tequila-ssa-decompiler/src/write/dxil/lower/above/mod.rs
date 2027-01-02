//! A value that several statements in a row make for themselves is made once,
//! above the first of them: `if (a) { .. x * 4 .. } if (b) { .. x * 4 .. }`.
//! No arm stands in front of the other, so no driver joins the two.
//!
//! Above, the line runs once whatever happens, so the statements have to run it
//! more than once between them, as far as one can guess: some lane of a wave
//! mostly goes into a branch the lanes decide on, but one the whole wave decides
//! on is a switch, as good as off. The two arms of one `if` count for one.
//!
//! The value waits in a register from the first statement to the last, so it
//! goes up only where the program has registers left for it ([`room`]).

mod room;

use crate::hash::{Map as HashMap, Set as HashSet};

use crate::clean::{Body, Clean, Op, Stmt, Ty, Value};
use crate::edit::replace;
use crate::hash::Map;
use room::Room;

pub(super) fn run(p: &mut Clean) -> bool {
    let mut w = Walk {
        p,
        same: numbers(p),
        homes: Homes::new(p),
        room: Room::new(p),
        raised: HashSet::default(),
        lines: HashMap::default(),
        other: HashMap::default(),
    };
    w.body(p.main);
    let Walk { raised, mut lines, other, .. } = w;
    if other.is_empty() {
        return false;
    }
    for (b, body) in p.bodies.iter_mut().enumerate() {
        let mut out = Vec::with_capacity(body.len());
        for (i, &s) in body.iter().enumerate() {
            out.extend(lines.remove(&(Body(b as u32), i)).into_iter().flatten().map(Stmt::Let));
            if !matches!(s, Stmt::Let(v) if raised.contains(&v)) {
                out.push(s);
            }
        }
        *body = out;
    }
    replace(p, |v| other.get(&v).copied());
    true
}

/// Per value the first one that is made in the same way.
fn numbers(p: &Clean) -> Vec<Value> {
    let mut n = Numbers { p, first: Map::default(), same: vec![Value::NONE; p.values.len()] };
    crate::clean::each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) = s {
            n.number(v);
        }
    });
    n.same
}

struct Numbers<'a> {
    p: &'a Clean,
    first: Map<(Op, Ty, bool, [Value; 4]), Value>,
    same: Vec<Value>,
}

impl Numbers<'_> {
    fn number(&mut self, v: Value) -> Value {
        if v == Value::NONE {
            return v;
        }
        let known = self.same[v.0 as usize];
        if known != Value::NONE {
            return known;
        }
        let d = self.p.def(v);
        let first = if d.op.pure() {
            let args = d.args.map(|a| self.number(a));
            *self.first.entry((d.op, d.ty, d.precise, args)).or_insert(v)
        } else {
            v
        };
        self.same[v.0 as usize] = first;
        first
    }
}

/// Per value the body with its line, and per body the one round it.
struct Homes {
    made: Vec<Option<Body>>,
    round: Vec<Option<Body>>,
}

impl Homes {
    fn new(p: &Clean) -> Homes {
        let mut h = Homes { made: vec![None; p.values.len()], round: vec![None; p.bodies.len()] };
        for (b, lines) in p.bodies.iter().enumerate() {
            let b = Some(Body(b as u32));
            for s in lines {
                match *s {
                    Stmt::Let(v) => h.made[v.0 as usize] = b,
                    Stmt::If { then, other, .. } => {
                        h.round[then.0 as usize] = b;
                        h.round[other.0 as usize] = b;
                    }
                    Stmt::Loop { body, .. } => h.round[body.0 as usize] = b,
                    _ => {}
                }
            }
        }
        h
    }

    /// Whether the line of `v` is in `b` or a body round it. A constant has none.
    fn sees(&self, b: Body, v: Value) -> bool {
        let home = self.made[v.0 as usize];
        home.is_none() || std::iter::successors(Some(b), |b| self.round[b.0 as usize]).any(|b| Some(b) == home)
    }
}

/// A line in a statement of the body that is looked at.
struct Made {
    v: Value,
    /// Which of the values made in this body it is, by when the first came.
    n: usize,
    /// The number of the statement.
    at: usize,
    /// The line is the statement itself.
    here: bool,
    chance: u32,
}

/// That a wave runs a line it is certain to run.
const CERTAIN: u32 = 1 << 16;

struct Walk<'a> {
    p: &'a Clean,
    same: Vec<Value>,
    homes: Homes,
    room: Room,
    raised: HashSet<Value>,
    /// The raised ones by the statement they go in front of.
    lines: HashMap<(Body, usize), Vec<Value>>,
    /// What to read in place of a value whose line goes.
    other: HashMap<Value, Value>,
}

impl Walk<'_> {
    /// The outermost body first: what has a place there needs none further in.
    fn body(&mut self, b: Body) {
        let p = self.p;
        // Most are made once: one list of all, and none for each value.
        let mut order: Map<Value, usize> = Map::default();
        let mut all: Vec<Made> = vec![];
        for (at, s) in p.body(b).iter().enumerate() {
            let here = matches!(s, Stmt::Let(_));
            each_made(p, s, CERTAIN, &mut |v, chance| {
                if may_rise(p, v) && !self.other.contains_key(&v) && !self.raised.contains(&v) {
                    let next = order.len();
                    let n = *order.entry(self.same[v.0 as usize]).or_insert(next);
                    all.push(Made { v, n, at, here, chance });
                }
            });
        }
        let mut seen: HashSet<Value> = HashSet::default();
        all.sort_by_key(|m| m.n);
        for made in all.chunk_by(|a, b| a.n == b.n) {
            if self.join(b, made, &seen) {
                seen.insert(self.same[made[0].v.0 as usize]);
            }
        }
        for s in p.body(b) {
            match *s {
                Stmt::If { then, other, .. } => {
                    self.body(then);
                    self.body(other);
                }
                Stmt::Loop { body, .. } => self.body(body),
                _ => {}
            }
        }
    }

    /// Lets the first of `made` stand for all of them, in `b`. `seen`: what
    /// stands in `b` already.
    fn join(&mut self, b: Body, made: &[Made], seen: &HashSet<Value>) -> bool {
        let first = &made[0];
        let runs = made.chunk_by(|a, b| a.at == b.at).map(|m| m.iter().map(|m| m.chance).sum::<u32>().min(CERTAIN));
        // A first one that stands in the body runs as it is.
        let least = if first.here { 0 } else { CERTAIN };
        if made.iter().all(|m| m.at == first.at) || runs.sum::<u32>() <= least {
            return false;
        }
        let mut stands = first.here;
        if !stands {
            stands = true;
            self.p.each_arg(first.v, |a| stands &= self.homes.sees(b, a) || seen.contains(&self.same[a.0 as usize]));
        }
        let same: Vec<Value> = made.iter().map(|m| m.v).collect();
        let place = if first.here { self.room.made(first.v) } else { self.room.place(b, first.at) };
        if !stands || !self.room.take(self.p, &same, place, &self.other) {
            return false;
        }
        if !first.here {
            self.raised.insert(first.v);
            self.lines.entry((b, first.at)).or_default().push(first.v);
            self.homes.made[first.v.0 as usize] = Some(b);
        }
        self.other.extend(same[1..].iter().map(|&v| (v, first.v)));
        true
    }
}

/// A whole division stays behind the question that keeps it from a 0.
fn may_rise(p: &Clean, v: Value) -> bool {
    let d = p.def(v);
    let divides = matches!(d.op, Op::UnsignedDiv | Op::UnsignedRem | Op::SignedDiv | Op::SignedRem);
    d.op.pure() && d.args[0] != Value::NONE && !divides
}

/// Calls `f` with every value `s` makes, and how likely a wave is to make it.
fn each_made(p: &Clean, s: &Stmt, chance: u32, f: &mut impl FnMut(Value, u32)) {
    match *s {
        Stmt::Let(v) => f(v, chance),
        Stmt::If { when, then, other } => {
            let chance = if p.def(when).uniform { chance / 2 } else { chance };
            p.body(then).iter().chain(p.body(other)).for_each(|s| each_made(p, s, chance, f));
        }
        Stmt::Loop { body, .. } => p.body(body).iter().for_each(|s| each_made(p, s, chance, f)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::{check, each_line, text};
    use crate::run::{Memory, run as compute};

    const HEAD: &str = "
program { stage: Compute { threads: [64, 1, 1] }, wave: 64 }
r0 = { class: Write, shape: Bytes, element: None, channels: 0, bound: Root { slot: 0 } }
%0 = Input(GroupIndex) : u32
%1 = Input(GroupId(0)) : u32 uniform
";
    /// Two questions of the lanes, two of the wave.
    const ASKED: &str = "%2 = Compare(UnsignedLt) %0 40u : bool
        %3 = Compare(UnsignedLt) %0 9u : bool
        %4 = Compare(UnsignedLt) %1 1u : bool uniform
        %5 = Compare(UnsignedLt) %1 7u : bool uniform\n";

    /// Lines that keep `(5 * index + 3) ^ n` at byte `256 * n + 4 * index`; they
    /// are numbered from `10 * n`.
    fn keep(n: u32) -> String {
        let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(|k| 10 * n + k);
        let from = 256 * n;
        format!(
            "%{a} = IntMul %0 5u : u32\n%{b} = IntAdd %{a} 3u : u32\n%{c} = Xor %{b} {n}u : u32\n%{d} = ShiftLeft %0 2u : u32
            %{e} = Or %{d} {from}u : u32
            do Access({{ on: {{ resource: r0 }}, at: Bytes(at %{e}), what: Store {{ mask: 1, data: %{c} }} }}) : u32\n"
        )
    }

    /// The products and sums left in the lines, which leave the same memory as
    /// all of them.
    fn left(body: &str) -> [usize; 2] {
        let before = text::parse(&format!("{HEAD}{{ {ASKED}{body} }}")).unwrap();
        check::check(&before).unwrap();
        let mut after = before.clone();
        run(&mut after);
        check::check(&after).unwrap();
        let mut a = Memory { buffers: vec![vec![0; 256]], ..Memory::default() };
        let mut b = a.clone();
        compute(&before, [2, 1, 1], &mut a).unwrap();
        compute(&after, [2, 1, 1], &mut b).unwrap();
        assert_eq!(a, b, "{}", text::print(&after));
        let mut count = [0; 2];
        each_line(&after, after.main, &mut |s| {
            if let Stmt::Let(v) = s {
                count[0] += usize::from(after.def(v).op == Op::IntMul);
                count[1] += usize::from(after.def(v).op == Op::IntAdd);
            }
        });
        count
    }

    #[test]
    fn what_two_ifs_make_is_made_above_them() {
        assert_eq!(left(&format!("if %2 {{ {} }} if %3 {{ {} }}", keep(1), keep(2))), [1, 1]);
        // Deep in another statement, and in a loop.
        let deep = format!("if %2 {{ if %3 {{ {} }} }} loop L0 {{ {} break L0 }}", keep(1), keep(2));
        assert_eq!(left(&deep), [1, 1]);
        // One stands above already.
        assert_eq!(left(&format!("{} if %4 {{ {} }}", keep(1), keep(2))), [1, 1]);
    }

    #[test]
    fn a_line_that_may_never_run_stays() {
        assert_eq!(left(&format!("if %2 {{ {} }} else {{ {} }}", keep(1), keep(2))), [2, 2]);
        assert_eq!(left(&format!("if %4 {{ {} }} if %5 {{ {} }}", keep(1), keep(2))), [2, 2]);
        // With a third place more than one of them runs.
        assert_eq!(left(&format!("if %4 {{ {} }} if %5 {{ {} }} if %2 {{ {} }}", keep(1), keep(2), keep(3))), [1, 1]);
    }

    #[test]
    fn a_division_stays_behind_its_question() {
        let one = |n: u32| {
            let (yes, over) = (10 * n + 5, 10 * n + 6);
            let lines = keep(n).replace("IntMul %0 5u", &format!("IntMul %{over} 5u"));
            format!(
                "%{yes} = Compare(IntNe) %0 0u : bool\nif %{yes} {{ %{over} = UnsignedDiv 900u %0 : u32\n{lines} }}\n"
            )
        };
        assert_eq!(left(&format!("{}{}", one(1), one(2))), [2, 2]);
    }

    /// The value would wait while `n` others are read.
    #[test]
    fn a_full_program_makes_it_again() {
        let between = |n: u32| {
            let made: String = (100..100 + n).map(|v| format!("%{v} = Xor %0 {v}u : u32\n")).collect();
            let sum = |v: u32| format!("%{} = Or %{v} %{} : u32\n", v + 100, if v == 100 { 101 } else { v + 99 });
            let sums: String = (100..100 + n).map(sum).collect();
            format!(
                "if %2 {{ {} }} {made}{sums} do Access({{ on: {{ resource: r0 }}, at: Bytes(0), what: Store {{ mask: 1, data: %{} }} }}) : u32
                if %3 {{ {} }}",
                keep(1),
                199 + n,
                keep(2)
            )
        };
        assert_eq!(left(&between(20)), [1, 1]);
        assert_eq!(left(&between(60)), [2, 2]);
    }
}
