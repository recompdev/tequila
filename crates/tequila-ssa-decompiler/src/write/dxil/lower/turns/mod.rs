//! Every loop whose end is not in its own form gets a limit of turns: one that
//! never ends hangs the card, and on this card a hang can force a reboot. The
//! console has no such limit, so ours has to stay above what the title asks
//! for: it is as much work as a lane may do, whatever is known of the loop.
//! [`ended`] looks at the finished program once more.
//!
//! - A walk of the bits of a word, or of a known number of them, ends by itself and gets none, and so does
//!   the walk of a ray through a scene.
//! - The limit acts at the loop's own exit, where every turn comes by one that
//!   breaks: past it the lane goes on after the loop, the way the loop already
//!   leaves. Where there is no such exit it is a break at the head. It is
//!   never the end of the program.
//! - A loop whose own end is proved keeps a limit above it: with none the
//!   driver unrolls the loop whole. The one that gets none is a loop of few
//!   turns that mostly asks which turn it is.
//! - A loop that nothing leaves gets no limit either, and [`ended`] refuses the
//!   program: the title has no such loop, so it is one we read wrong, and a limit
//!   would hide that behind some empty turns.
//! - A bound read at run time takes the limit in itself, once before the loop:
//!   then a turn costs nothing more. Never a constant one, for the same reason.
//! - A walk of a list in memory is held by the words of the view its links are
//!   in: one that ends reads no word twice.

mod ended;
mod ends;
mod room;
mod walk;

use crate::clean::{
    Access, AccessId, Address, Body, Bound, Class, Clean, Compare, Def, Join, Loop, Op, Scalar, Stage, Stmt, Ty, Value,
    What, each_line,
};
pub(in crate::write::dxil) use ended::ended;
use ends::{End, Ends, Exit, Fold, Meets};
use walk::Turn;

/// What is known of a loop's end, and the turns it may take: the limit it gets,
/// or its own end where that is proved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Turns {
    pub ends: By,
    pub most: u32,
    /// How many loops stand round it whose end is not proved, itself too.
    pub nest: usize,
    /// The operations of one turn, those of a loop inside once.
    pub size: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum By {
    /// A count against a constant, a lane less each turn, or no second turn.
    Itself,
    /// A walk of the bits of one word or of several. It gets no limit.
    Bits,
    /// A ray query that has no more triangles. Nor does it.
    Query,
    /// A count against a number read at run time.
    Count,
    /// A list in memory, by its end marker.
    List,
    /// Nothing is known of it.
    Unknown,
}

/// The loops of `p`, an outer one before those in it.
pub(in crate::write::dxil) fn loops(p: &Clean) -> Vec<Turns> {
    let mut loops = Vec::new();
    find(p, p.main, &mut Vec::new(), &mut loops);
    let of = |l: &Found| {
        let ends = match l.end {
            None => return Turns { ends: By::Itself, most: 1, nest: 0, size: size(p, l.body) },
            Some(None) => By::Unknown,
            Some(Some(end)) => match end.ends {
                Ends::AtMost(_) | Ends::Lanes => By::Itself,
                Ends::Bits(_) => By::Bits,
                Ends::Query => By::Query,
                Ends::Counted => By::Count,
                Ends::Listed(_) => By::List,
            },
        };
        let most = match l.end {
            Some(Some(End { ends: Ends::AtMost(n), .. })) => n,
            Some(Some(End { ends: Ends::Bits(n), .. })) => n,
            Some(Some(End { ends: Ends::Lanes, .. })) => ends::LANES,
            Some(Some(End { ends: Ends::Query, .. })) => u32::MAX,
            _ => limit(p, &loops, l),
        };
        Turns { ends, most, nest: nest(p, &loops, l), size: size(p, l.body) }
    };
    loops.iter().map(of).collect()
}

/// The least limit. A pixel program walks the bits of four words in one loop:
/// more than 128.
pub(super) fn least(stage: Stage) -> u32 {
    match stage {
        Stage::Compute { .. } => 1 << 12,
        Stage::Vertex | Stage::Pixel { .. } | Stage::Mesh { .. } | Stage::Geometry { .. } => 1 << 8,
    }
}

/// Outside compute: the operations one lane may run in a loop whose bound is
/// garbage. A whole screen of such pixels is a part of a second, not a hang.
const WORK: usize = 1 << 19;
/// The same for two such loops, one in the other, and the most turns of each.
const NESTED: (usize, usize) = (1 << 21, 1 << 9);
const COUNTED: usize = 1 << 12;

/// The limit of a loop without a proved end. `size`: the operations of a turn, of the outermost loop round it.
/// `nest`: how many loops without a proved end stand in each other here.
fn open_limit(stage: Stage, size: usize, nest: usize) -> u32 {
    match stage {
        // A few operations that clear or copy n * n elements.
        Stage::Compute { .. } if nest == 1 && size <= 16 => 1 << 16,
        Stage::Compute { .. } => least(stage),
        _ => {
            let turns = match nest {
                1 => (WORK / size.max(1)).min(COUNTED),
                2 => (NESTED.0 / size.max(1)).isqrt().min(NESTED.1),
                _ => 0,
            };
            least(stage).max(turns as u32)
        }
    }
}

/// A loop and what is known of it. A body has one place, so it names the loop.
struct Found {
    name: Loop,
    body: Body,
    /// The body the loop stands in.
    around: Body,
    /// `None`: no way leads to a second turn.
    end: Option<Option<End>>,
    exits: Vec<Exit>,
}

/// The limits of loops from another form of the program, where more shows of
/// their ends: none gets a lower one.
pub(super) type Limits = Vec<(Loop, u32)>;

/// Runs once: a loop that has a limit would get a second one.
pub(super) fn run(p: &mut Clean, known: &[(Loop, u32)]) -> bool {
    let mut loops = Vec::new();
    find(p, p.main, &mut Vec::new(), &mut loops);
    let held = |l: &&Found| {
        l.end.is_some_and(|e| !e.is_some_and(|e| e.ends.alone())) && !is_better_open(p, l) && ends::leaves(p, l.name, l.body)
    };
    let known = |l: &Found| known.iter().find(|k| k.0 == l.name).map_or(0, |k| k.1);
    let limits: Vec<_> = loops.iter().filter(held).map(|l| (l, limit(p, &loops, l).max(known(l)))).collect();
    // From the outside in, so that the lines `exits` counted still stand there.
    for &(l, limit) in &limits {
        hold(p, l, limit);
    }
    !limits.is_empty()
}

/// The loops of `b`, an outer one before those in it. `above`: the bodies this
/// one stands in, with the line in each.
fn find(p: &Clean, b: Body, above: &mut Vec<(Body, usize)>, out: &mut Vec<Found>) {
    for (at, &line) in p.body(b).iter().enumerate() {
        above.push((b, at));
        match line {
            Stmt::If { then, other, .. } => {
                find(p, then, above, out);
                find(p, other, above, out);
            }
            Stmt::Loop { name, body } => {
                let turn = Turn::of(p, name, body);
                let end = turn.repeats().then(|| turn.end(|j| before(p, above, j)));
                out.push(Found { name, body, around: b, end, exits: turn.exits() });
                find(p, body, above, out);
            }
            _ => {}
        }
        above.pop();
    }
}

/// The constant that join `j` holds at the last of `above`.
fn before(p: &Clean, above: &[(Body, usize)], j: Join) -> Option<u32> {
    for (n, &(b, at)) in above.iter().enumerate().rev() {
        for &line in p.body(b)[..at].iter().rev() {
            match line {
                Stmt::Set(to, v) if to == j => return p.constant(v),
                _ if ends::has(p, line, |s| matches!(s, Stmt::Set(to, _) if to == j)) => return None,
                _ => {}
            }
        }
        // The body of a loop: an earlier turn may have set it.
        let (up, line) = *above.get(n.checked_sub(1)?)?;
        if matches!(p.body(up)[line], Stmt::Loop { .. }) {
            return None;
        }
    }
    None
}

/// The operations of one turn, those of an inner loop once.
fn size(p: &Clean, b: Body) -> usize {
    let mut n = 0;
    each_line(p, b, &mut |s| {
        n += match s {
            Stmt::Let(v) => match p.def(v).op {
                Op::Join(_) | Op::Vector | Op::Part(_) | Op::Bits | Op::Access(_) => usize::from(matches!(p.def(v).op, Op::Access(_))),
                _ => usize::from(p.ty(v).width),
            },
            Stmt::Do(_) | Stmt::If { .. } | Stmt::Loop { .. } => 1,
            _ => 0,
        }
    });
    n
}

fn limit(p: &Clean, loops: &[Found], l: &Found) -> u32 {
    let least = least(p.stage);
    match l.end {
        // Ours acts a turn later than the title's.
        Some(Some(End { ends: Ends::AtMost(n), .. })) => least.max(n),
        Some(_) => {
            let around = loops.iter().filter(open).filter(|o| holds(p, o, l)).map(|o| size(p, o.body)).max();
            let deepest = loops.iter().filter(open).filter(|i| holds(p, l, i)).map(|i| nest(p, loops, i)).max();
            open_limit(p.stage, around.unwrap_or(0), deepest.unwrap_or(1)).max(least)
        }
        None => least,
    }
}

/// A loop whose end is not proved.
fn open(l: &&Found) -> bool {
    l.end.is_some_and(|e| !e.is_some_and(|e| e.ends.alone() || matches!(e.ends, Ends::AtMost(_))))
}

fn holds(p: &Clean, outer: &Found, inner: &Found) -> bool {
    outer.body == inner.body || inside(p, outer.body, inner.body)
}

/// The open loops that `l` stands in, itself too.
fn nest(p: &Clean, loops: &[Found], l: &Found) -> usize {
    loops.iter().filter(open).filter(|o| holds(p, o, l)).count()
}

fn inside(p: &Clean, outer: Body, inner: Body) -> bool {
    let mut found = false;
    each_line(p, outer, &mut |s| found |= matches!(s, Stmt::Loop { body, .. } if body == inner));
    found
}

/// Lines to be put somewhere.
struct Lines<'a> {
    p: &'a mut Clean,
    lines: Vec<Stmt>,
}

impl Lines<'_> {
    fn def(&mut self, op: Op, ty: Ty, args: &[Value], uniform: bool) -> Value {
        let mut all = [Value::NONE; 4];
        all[..args.len()].copy_from_slice(args);
        self.p.add(Def { op, ty, args: all, uniform, precise: false, place: u32::MAX })
    }

    fn word(&mut self, k: u32) -> Value {
        self.def(Op::Constant(k), Ty::U32, &[], true)
    }

    /// A line that makes a word, or a condition for a compare.
    fn make(&mut self, op: Op, args: &[Value]) -> Value {
        let uniform = args.iter().all(|&a| self.p.def(a).uniform);
        let ty = if matches!(op, Op::Compare(_) | Op::BoolAnd | Op::BoolOr) { Ty::BOOL } else { Ty::U32 };
        let v = self.def(op, ty, args, uniform);
        self.lines.push(Stmt::Let(v));
        v
    }

    /// Reads a join of one 32-bit integer, as its own type.
    fn read(&mut self, j: Join, uniform: bool) -> Value {
        let ty = self.p.joins[j.0 as usize];
        let v = self.def(Op::Join(j), ty, &[], uniform);
        self.lines.push(Stmt::Let(v));
        v
    }

    /// `v + k`, for a `k` of either sign.
    fn plus(&mut self, v: Value, k: i64) -> Value {
        if k == 0 {
            return v;
        }
        let k = self.word(k as u32);
        self.make(Op::IntAdd, &[v, k])
    }

    /// Puts the lines in front of line `at` of `b`.
    fn put(self, b: Body, at: usize) {
        self.p.bodies[b.0 as usize].splice(at..at, self.lines);
    }
}

/// The most turns of a loop the driver may unroll.
const FEW: u32 = 32;

/// Whether a loop with few turns is mostly questions which turn it is: the
/// console had an array in registers there, and the driver answers them all
/// where it unrolls the loop.
fn is_better_open(p: &Clean, l: &Found) -> bool {
    let few = matches!(l.end, Some(Some(End { ends: Ends::AtMost(n), .. })) if n <= FEW);
    few && 3 * asks_for_the_turn(p, l.body) >= size(p, l.body)
}

/// The operations of `size` that are `count + k == c ? a : b`.
fn asks_for_the_turn(p: &Clean, b: Body) -> usize {
    let is_known = |v: Value| p.constant(v).is_some();
    let asks = |v: Value| {
        let Def { op: Op::Compare(Compare::IntEq | Compare::IntNe), args: [count, k, ..], .. } = *p.def(v) else { return false };
        let count = match *p.def(count) {
            Def { op: Op::IntAdd, args: [count, k, ..], .. } if is_known(k) => count,
            _ => count,
        };
        is_known(k) && matches!(p.def(count).op, Op::Join(_))
    };
    let mut n = 0;
    each_line(p, b, &mut |s| {
        if let Stmt::Let(v) = s
            && let Def { op: Op::Select, args: [when, ..], .. } = *p.def(v)
            && asks(when)
        {
            n += usize::from(p.ty(v).width);
        }
    });
    n
}

/// Puts the limit on loop `l`: it leaves at its exit on turn `limit + 1`.
fn hold(p: &mut Clean, l: &Found, limit: u32) {
    let end = l.end.flatten();
    let mut above = Lines { p, lines: Vec::new() };
    if let Some(End { fold: Some(fold), ends: Ends::Counted }) = end {
        let bound = folded(&mut above, fold, limit);
        // Each compare in the loop that asks the same, or its opposite: `ended`
        // sees them as one question.
        let mut same = vec![fold.compare];
        each_line(above.p, l.body, &mut |s| {
            if let Stmt::Let(v) = s
                && v != fold.compare
                && walk::twin(above.p, v, fold.compare).is_some()
            {
                same.push(v);
            }
        });
        for v in same {
            let args = &mut above.p.values[v.0 as usize].args[..2];
            args.iter_mut().filter(|a| **a == fold.bound).for_each(|a| *a = bound);
        }
        let at = place(above.p, l);
        return above.put(l.around, at);
    }

    let mut most = above.word(limit);
    if let Some(End { ends: Ends::Listed(Some(link)), .. }) = end
        && let Some(words) = words_of_view(&mut above, l, link)
    {
        most = above.make(Op::UnsignedMin, &[words, most]);
    }
    let zero = above.word(0);
    above.p.joins.push(Ty::U32);
    let counter = Join(above.p.joins.len() as u32 - 1);
    above.lines.push(Stmt::Set(counter, zero));
    let at = place(above.p, l);
    above.put(l.around, at);

    // The lanes in a loop began it together, so they are all on one turn.
    let mut head = Lines { p, lines: Vec::new() };
    let turns = head.read(counter, true);
    let next = head.plus(turns, 1);
    head.lines.push(Stmt::Set(counter, next));
    let Some(exit) = l.exits.iter().find(|e| e.breaks) else {
        let over = head.make(Op::Compare(Compare::UnsignedLe), &[most, turns]);
        head.p.bodies.extend([vec![Stmt::Break(l.name)], vec![]]);
        let n = head.p.bodies.len() as u32;
        head.lines.push(Stmt::If { when: over, then: Body(n - 2), other: Body(n - 1) });
        return head.put(l.body, 0);
    };
    head.put(l.body, 0);
    let mut test = Lines { p, lines: Vec::new() };
    let when = if exit.leaves {
        let over = test.make(Op::Compare(Compare::UnsignedLe), &[most, turns]);
        test.make(Op::BoolOr, &[exit.when, over])
    } else {
        let more = test.make(Op::Compare(Compare::UnsignedLt), &[turns, most]);
        test.make(Op::BoolAnd, &[exit.when, more])
    };
    // Behind the lines just put at the head.
    let at = exit.at + if exit.body == l.body { 3 } else { 0 };
    let Stmt::If { when: old, .. } = &mut test.p.bodies[exit.body.0 as usize][at] else { unreachable!("an exit is an if") };
    *old = when;
    test.put(exit.body, at);
}

/// The line of `l` in the body it stands in.
fn place(p: &Clean, l: &Found) -> usize {
    let own = |s: &Stmt| matches!(s, Stmt::Loop { body, .. } if *body == l.body);
    p.body(l.around).iter().position(own).expect("the loop stands where it was found")
}

/// A bound that the count meets on turn `limit + 1`, or the title's where that
/// is met before.
fn folded(o: &mut Lines, f: Fold, limit: u32) -> Value {
    match f.meets {
        Meets::Equal => {
            // Turns from the first value to the bound, however it wraps.
            let start = o.read(f.counter, false);
            let start = o.plus(start, f.first);
            let up = f.step > 0;
            let far = if up { [f.bound, start] } else { [start, f.bound] };
            let far = o.make(Op::IntSub, &far);
            let most = o.word(limit);
            let far = o.make(Op::UnsignedMin, &[far, most]);
            o.make(if up { Op::IntAdd } else { Op::IntSub }, &[start, far])
        }
        Meets::Order { start, past, signed } => {
            let last = o.word(start + f.step as u32 * limit - u32::from(past));
            o.make(if signed { Op::SignedMin } else { Op::UnsignedMin }, &[f.bound, last])
        }
    }
}

/// How many turns a walk of a list may take whose links the load `link` reads:
/// one for each word of the view, one for a link past its end, which reads 0
/// wherever it is. `None` where the view has no size, or the loop chooses it.
fn words_of_view(o: &mut Lines, l: &Found, link: Value) -> Option<Value> {
    let Op::Access(a) = o.p.def(link).op else { return None };
    let a = *o.p.access(a);
    let on = a.on?;
    let r = &o.p.resources[on.resource.0 as usize];
    if r.class == Class::Constants || matches!(r.bound, Bound::Root { .. }) {
        return None;
    }
    if let Some(index) = on.index {
        let mut inside = false;
        each_line(o.p, l.body, &mut |s| inside |= s == Stmt::Let(index));
        if inside {
            return None;
        }
    }
    o.p.accesses.push(Access { at: Address::Whole, what: What::Size { level: None, mask: 1 }, field: None, ..a });
    let id = AccessId(o.p.accesses.len() as u32 - 1);
    let bytes = o.def(Op::Access(id), Ty::one(Scalar::U32), &[], !on.per_lane);
    o.lines.push(Stmt::Let(bytes));
    let two = o.word(2);
    let words = o.make(Op::ShiftRight, &[bytes, two]);
    Some(o.plus(words, 1))
}

#[cfg(test)]
#[path = "../turns_tests.rs"]
mod tests;
