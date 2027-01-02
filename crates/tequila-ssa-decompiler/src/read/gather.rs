//! Ways that go past the place where their text ends. The console compiler
//! writes lines that several arms end with once, and sends a way whose next
//! question is answered already to its end; both leave a graph without a text.
//! The ways to the one place and to the other come together before both, with
//! the answer which it is: what the author asked there, or a flag.

use crate::hash::Map as HashMap;

use super::Refused;
use super::lift::{Draft, DraftExit, DraftNode};
use super::values::Graph;
use crate::clean::{Access, AccessId, Address, Class, Clean, Def, Join, Level, Offset, Op, ResourceId, Stmt, Ty, Value, What};
use crate::uniform::plainly;

/// A way from (a node under) `from` to `to` where the text goes on with
/// `next`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Past {
    pub from: usize,
    pub to: usize,
    pub next: usize,
}

/// Puts a node before the two places; `false` where that would not help.
pub fn gather(d: &mut Draft, w: Past) -> Result<bool, Refused> {
    for t in [w.to, w.next] {
        if d.graph.goes_back(w.from, t) && next_turn(d, w.from, t)? {
            return Ok(true);
        }
    }
    let g = &d.graph;
    // Seen from outside a loop its header belongs to what is round it.
    let round = |n: usize| match g.inner[n] {
        Some(l) if g.loops[l].header == n => g.loops[l].outer,
        l => l,
    };
    let mut top = g.above[w.next];
    while !g.dominates(top, w.from) {
        top = g.above[top];
    }
    // In the inner one of the loops the two places are in: from outside a loop
    // only its header can be reached.
    let deep = |n: usize| std::iter::successors(round(n), |&l| g.loops[l].outer).count();
    let ring = round(if deep(w.to) > deep(w.next) { w.to } else { w.next });
    let inside = |n: usize| g.dominates(top, n) && ring.is_none_or(|l| g.loops[l].has[n]);
    let onwards = |t: usize| g.before[t].iter().copied().filter(move |&n| !g.goes_back(n, t));
    // A way that comes from the one place to the other is behind it already.
    let (after_next, after_to) = (g.behind(w.next), g.behind(w.to));
    let past: Vec<usize> = onwards(w.to).filter(|&n| inside(n) && !after_next[n]).collect();
    let mends = !past.is_empty() && w.next != w.to;
    let mut from: Vec<usize> = onwards(w.next).filter(|&n| inside(n) && !after_to[n]).chain(past).collect();
    from.sort_unstable();
    from.dedup();
    // The source asked once, behind the arms, or samples there: lanes of both
    // arms sample together, and once.
    let once = mends && (samples(d, w.next) || one_question(d, &from, w));
    if !once && copy(d, w.next) {
        return renew(d);
    }
    if !mends {
        return Ok(false);
    }

    d.p.joins.push(Ty::BOOL);
    let which = Join(d.p.joins.len() as u32 - 1);
    let place = d.nodes[w.next].lines.first().map_or(u32::MAX, |l| match *l {
        Stmt::Let(v) | Stmt::Do(v) => d.p.def(v).place,
        _ => u32::MAX,
    });
    let mut make = |op, arg, place| {
        d.p.add(Def { op, ty: Ty::BOOL, args: [arg, Value::NONE, Value::NONE, Value::NONE], uniform: false, precise: false, place })
    };
    let read = make(Op::Join(which), Value::NONE, place);
    let [no, yes] = [0, 1].map(|b| make(Op::Constant(b), Value::NONE, u32::MAX));
    let node = d.nodes.len();
    let exit = DraftExit::Split { when: read, yes: w.next, no: w.to };
    d.nodes.push(DraftNode { lines: vec![Stmt::Let(read)], exit, sets: vec![] });
    let mut answers = vec![];
    for n in from {
        let own = &mut d.nodes[n];
        // The way back to a loop's start is not one of these.
        let to = |t: usize| if (t == w.next || t == w.to) && !d.graph.goes_back(n, t) { node } else { t };
        let answer = match own.exit {
            DraftExit::Split { when, yes: a, no: b } if to(a) == node && to(b) == node && a != b => {
                own.exit = DraftExit::All(node);
                if a == w.next {
                    when
                } else if let Def { op: Op::BoolNot, args, .. } = *d.p.def(when) {
                    args[0]
                } else {
                    let def = Def { op: Op::BoolNot, args: [when, Value::NONE, Value::NONE, Value::NONE], ..*d.p.def(when) };
                    let v = d.p.add(Def { ty: Ty::BOOL, ..def });
                    own.lines.push(Stmt::Let(v));
                    v
                }
            }
            DraftExit::Split { when, yes: a, no: b } => {
                own.exit = DraftExit::Split { when, yes: to(a), no: to(b) };
                if [a, b].iter().any(|&t| t == w.next && to(t) == node) { yes } else { no }
            }
            DraftExit::All(t) => {
                own.exit = DraftExit::All(to(t));
                if t == w.next { yes } else { no }
            }
            DraftExit::End => continue,
        };
        // What the two places take is stored on the way to the new node: on the
        // way to the other nobody reads it.
        own.sets.iter_mut().for_each(|s| s.0 = to(s.0));
        own.sets.push((node, which, answer));
        answers.push(answer);
    }
    // Every way asks the same: it is asked here, once.
    let mut lines = vec![];
    if let [first, rest @ ..] = &answers[..]
        && rest.iter().all(|&a| alike(&d.p, *first, a, 0))
    {
        let when = again(&mut d.p, rest, *first, &mut lines);
        d.nodes.iter_mut().for_each(|n| n.sets.retain(|s| s.1 != which));
        d.nodes[node] = DraftNode { lines, exit: DraftExit::Split { when, yes: w.next, no: w.to }, sets: vec![] };
    }
    renew(d)
}

/// Whether each way in `from` asks which of the two places it goes to, and all
/// ask the same.
fn one_question(d: &Draft, from: &[usize], w: Past) -> bool {
    let asked = |&n: &usize| match d.nodes[n].exit {
        DraftExit::Split { mut when, mut yes, mut no } => {
            while let Def { op: Op::BoolNot, args, .. } = *d.p.def(when) {
                (when, yes, no) = (args[0], no, yes);
            }
            ((yes, no) == (w.next, w.to) || (yes, no) == (w.to, w.next)).then_some((when, yes))
        }
        _ => None,
    };
    let Some((first, yes)) = from.first().and_then(asked) else { return false };
    from[1..].iter().all(|n| asked(n).is_some_and(|(when, to)| to == yes && alike(&d.p, first, when, 0)))
}

/// Whether some line of `n` samples a texture.
fn samples(d: &Draft, n: usize) -> bool {
    accesses(d, n).any(|a| a.sampling().is_some())
}

fn accesses(d: &Draft, n: usize) -> impl Iterator<Item = &Access> {
    d.nodes[n].lines.iter().filter_map(|s| match *s {
        Stmt::Let(v) | Stmt::Do(v) => match d.p.def(v).op {
            Op::Access(a) => Some(d.p.access(a)),
            _ => None,
        },
        _ => None,
    })
}

/// Whether the lanes of one arm could tell that those of the other come to `n`
/// later: something is written there and read there or in an arm, or read there
/// and written in an arm. Where lanes of one wave come by different ways, also
/// two stores to one place: the last one stays.
fn meets_in_memory(d: &Draft, n: usize) -> bool {
    let g = &d.graph;
    let top = g.above[n];
    let arms: Vec<usize> =
        g.order.iter().copied().filter(|&k| k != top && k != n && g.dominates(top, k) && g.behind(k)[n]).collect();
    let of = |a: &Access| a.on.map(|on| on.resource);
    let round: Vec<&Access> = arms.iter().flat_map(|&k| accesses(d, k)).collect();
    let mut parts = None;
    let mut clash = |a: &Access, b: &Access| {
        let reads = |a: &Access| !matches!(a.what, What::Store { .. } | What::Size { .. });
        of(a) == of(b)
            && (a.writes() && reads(b)
                || reads(a) && b.writes()
                || a.writes() && b.writes() && *parts.get_or_insert_with(|| lanes_part(d, n, top, &arms)))
    };
    accesses(d, n).any(|a| accesses(d, n).any(|b| !std::ptr::eq(a, b) && clash(a, b)) || round.iter().any(|b| clash(a, b)))
}

/// Whether lanes of one wave may come to `n` by two ways: a question of `top`
/// or an arm leads to both, and the wave does not answer it as one.
fn lanes_part(d: &Draft, n: usize, top: usize, arms: &[usize]) -> bool {
    let g = &d.graph;
    // The ways into `n` behind the one from `k` to `t`.
    let ways = |k: usize, t: usize| -> Vec<usize> {
        if t == n {
            return vec![k];
        }
        let behind = g.behind(t);
        g.before[n].iter().copied().filter(|&w| w == t || behind[w]).collect()
    };
    [top].iter().chain(arms).any(|&k| match d.nodes[k].exit {
        DraftExit::Split { when, yes, no } if !plainly(&d.p, when) => {
            let no = ways(k, no);
            ways(k, yes).iter().any(|a| no.iter().any(|b| a != b))
        }
        _ => false,
    })
}

/// The most lines that are written again for the ways that share them.
const COPIED: usize = 128;

/// Lines several arms end with, each with values of its own, were written in
/// each: they go back there. Whether `n` is such a place. What stands behind
/// it alone, a loop it leads into too, reads its values: then it is none.
fn copy(d: &mut Draft, n: usize) -> bool {
    let g = &d.graph;
    let DraftExit::All(to) = d.nodes[n].exit else { return false };
    let ways = g.before[n].clone();
    let own = |w: usize| d.nodes[w].sets.iter().filter(|s| s.0 == n).map(|s| (s.1, s.2)).collect::<Vec<_>>();
    let first = own(ways[0]);
    let alone = |s: &Stmt| match *s {
        Stmt::Let(v) | Stmt::Do(v) => {
            let op = d.p.def(v).op;
            // A texture's level comes of the lanes that sample together.
            let quad = |a: AccessId| match d.p.access(a).what {
                What::Sample { how, .. } | What::Lod { how } => matches!(how.level, Level::Implicit | Level::Bias(_)),
                _ => false,
            };
            op.lanes().is_none() && !matches!(op, Op::GroupBarrier { .. } | Op::DeviceBarrier) && !matches!(op, Op::Access(a) if quad(a))
        }
        _ => false,
    };
    let fits = ways.len() > 1
        && !ways.iter().any(|&w| g.goes_back(w, n))
        && !g.dominates(n, to)
        && !g.goes_back(n, to)
        && ways[1..].iter().any(|&w| own(w) != first)
        && d.nodes[n].lines.iter().all(alone)
        && d.nodes[n].lines.len() * (ways.len() - 1) <= COPIED
        && !meets_in_memory(d, n);
    if !fits {
        return false;
    }
    for w in ways {
        let mut lines = d.nodes[n].lines.clone();
        let mut sets = d.nodes[n].sets.clone();
        let mut new: HashMap<Value, Value> = HashMap::default();
        for s in &mut lines {
            let (Stmt::Let(v) | Stmt::Do(v)) = s else { continue };
            let mut def = *d.p.def(*v);
            let now = |a: &mut Value| *a = new.get(a).copied().unwrap_or(*a);
            def.args.iter_mut().for_each(now);
            if let Op::Access(a) = def.op {
                let mut own = *d.p.access(a);
                own.each_value_mut(now);
                d.p.accesses.push(own);
                def.op = Op::Access(AccessId(d.p.accesses.len() as u32 - 1));
            }
            let made = d.p.add(def);
            new.insert(*v, made);
            *v = made;
        }
        for s in &mut sets {
            s.2 = new.get(&s.2).copied().unwrap_or(s.2);
        }
        let node = d.nodes.len();
        d.nodes.push(DraftNode { lines, exit: DraftExit::All(to), sets });
        let turn = |t: &mut usize| *t = if *t == n { node } else { *t };
        match &mut d.nodes[w].exit {
            DraftExit::All(t) => turn(t),
            DraftExit::Split { yes, no, .. } => [yes, no].into_iter().for_each(turn),
            DraftExit::End => {}
        }
        d.nodes[w].sets.iter_mut().for_each(|s| turn(&mut s.0));
    }
    true
}

/// How many lines deep two questions are compared.
const DEEP: u32 = 8;

/// Whether `a` and `b` are the same sum of the same things. Constants of a
/// buffer are what they were wherever they are read.
fn alike(p: &Clean, a: Value, b: Value, deep: u32) -> bool {
    if a == b {
        return true;
    }
    if a == Value::NONE || b == Value::NONE || deep > DEEP {
        return false;
    }
    let (x, y) = (*p.def(a), *p.def(b));
    let ops = match (x.op, y.op) {
        (Op::Access(i), Op::Access(j)) => match (constant(p, i), constant(p, j)) {
            (Some(i), Some(j)) => i == j,
            _ => false,
        },
        (i, j) => i == j && i.pure(),
    };
    ops && x.ty == y.ty && x.args.iter().zip(y.args).all(|(&a, b)| alike(p, a, b, deep + 1))
}

/// The buffer of constants and the byte that is read at a fixed place there.
fn constant(p: &Clean, a: AccessId) -> Option<(ResourceId, u32)> {
    let a = p.access(a);
    let on = a.on.filter(|on| on.index.is_none() && p.resources[on.resource.0 as usize].class == Class::Constants)?;
    match (a.at, a.what) {
        (Address::Bytes(Offset { value: None, fixed }), What::Load { mask: 1, level: None }) => Some((on.resource, fixed)),
        _ => None,
    }
}

/// `v` made again in `lines`, from what all the `others` like it share.
fn again(p: &mut Clean, others: &[Value], v: Value, lines: &mut Vec<Stmt>) -> Value {
    if v == Value::NONE || others.iter().all(|&o| o == v) {
        return v;
    }
    let mut def = *p.def(v);
    for k in 0..def.args.len() {
        let others: Vec<Value> = others.iter().map(|&o| p.def(o).args[k]).collect();
        def.args[k] = again(p, &others, def.args[k], lines);
    }
    if let Op::Access(a) = def.op {
        let own = *p.access(a);
        p.accesses.push(own);
        def.op = Op::Access(AccessId(p.accesses.len() as u32 - 1));
    }
    let made = p.add(def);
    if !matches!(def.op, Op::Constant(_)) {
        lines.push(Stmt::Let(made));
    }
    made
}

fn renew(d: &mut Draft) -> Result<bool, Refused> {
    let after = d.nodes.iter().map(|n| n.exit.targets()).collect();
    d.graph = Graph::new(vec![vec![]; d.nodes.len()], after)?;
    Ok(true)
}

/// The ways from a loop inside another to the outer one's next turn get a node
/// of their own after the inner loop. What they give the next turn waits in
/// joins of its own: this turn may still read the old.
fn next_turn(d: &mut Draft, from: usize, header: usize) -> Result<bool, Refused> {
    let g = &d.graph;
    let round = std::iter::successors(g.inner[from], |&l| g.loops[l].outer);
    let Some(inner) = round.take_while(|&l| g.loops[l].header != header).last() else { return Ok(false) };
    let ways: Vec<usize> = g.before[header].iter().copied().filter(|&n| g.loops[inner].has[n]).collect();
    if ways.is_empty() {
        return Ok(false);
    }
    let node = d.nodes.len();
    let mut own = DraftNode { exit: DraftExit::All(header), ..DraftNode::default() };
    let mut waits: Vec<(Join, Join)> = vec![];
    for n in ways {
        let to = |t: &mut usize| *t = if *t == header { node } else { *t };
        match &mut d.nodes[n].exit {
            DraftExit::All(t) => to(t),
            DraftExit::Split { yes, no, .. } => [yes, no].into_iter().for_each(to),
            DraftExit::End => {}
        }
        for s in d.nodes[n].sets.iter_mut().filter(|s| s.0 == header) {
            s.0 = node;
            s.1 = match waits.iter().find(|w| w.0 == s.1) {
                Some(w) => w.1,
                None => {
                    let ty = d.p.joins[s.1.0 as usize];
                    d.p.joins.push(ty);
                    let j = Join(d.p.joins.len() as u32 - 1);
                    waits.push((s.1, j));
                    let args = [Value::NONE; 4];
                    let read = d.p.add(Def { op: Op::Join(j), ty, args, uniform: false, precise: false, place: u32::MAX });
                    own.lines.push(Stmt::Let(read));
                    own.sets.push((header, s.1, read));
                    j
                }
            };
        }
    }
    d.nodes.push(own);
    renew(d)
}
