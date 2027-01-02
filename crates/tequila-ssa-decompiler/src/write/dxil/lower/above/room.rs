//! How many registers the values of a program take at each of its places, as
//! the lines stand.
//!
//! The driver orders the lines anew and has registers of its own, so the number
//! is no promise. What it is good for is a comparison: a value that waits where
//! the program is not at its fullest takes no wave away.

use crate::hash::Map as HashMap;
use std::ops::RangeInclusive;

use crate::clean::{Body, Clean, Join, Op, Scalar, Stmt, Value};

/// Registers of each lane, and of the whole wave.
type Count = [i32; 2];

/// Registers of each lane that cost no wave its place on the card, in a wave of
/// 64: there are 48, and some are the driver's. Half as many lanes, twice that.
const FREE: i32 = 32;

pub(super) struct Room {
    /// Per body the places of its statements.
    places: Vec<Vec<usize>>,
    /// Per value the place of its line.
    made: Vec<usize>,
    /// Per value where it is read.
    reads: Vec<Vec<usize>>,
    /// Per place the innermost loop round it.
    inside: Vec<Option<usize>>,
    loops: Vec<Turns>,
    taken: Vec<Count>,
    most: Count,
}

struct Turns {
    first: usize,
    last: usize,
    round: Option<usize>,
}

fn count(p: &Clean, v: Value) -> Count {
    let d = p.def(v);
    match d.op {
        // The registers of its operands, or none.
        Op::Constant(_) | Op::Vector | Op::Part(_) | Op::Bits => [0, 0],
        _ if d.ty.scalar == Scalar::Bool => [0, i32::from(p.wave / 32)],
        _ if d.uniform => [0, i32::from(d.ty.width)],
        _ => [i32::from(d.ty.width), 0],
    }
}

fn add(to: &mut Count, more: Count, times: i32) {
    to.iter_mut().zip(more).for_each(|(a, b)| *a += times * b);
}

impl Room {
    pub fn new(p: &Clean) -> Room {
        let mut r = Room {
            places: p.bodies.iter().map(|b| vec![0; b.len()]).collect(),
            made: vec![0; p.values.len()],
            reads: vec![vec![]; p.values.len()],
            inside: vec![],
            loops: vec![],
            taken: vec![],
            most: [0; 2],
        };
        let mut joins: Vec<Option<(usize, usize)>> = vec![None; p.joins.len()];
        r.walk(p, p.main, None, &mut joins);
        let mut steps: Vec<(usize, Count, i32)> = vec![];
        for v in (0..p.values.len() as u32).map(Value) {
            steps
                .extend(r.held(r.made(v), &r.reads[v.0 as usize]).map(|x| (x, count(p, v))).into_iter().flat_map(ends));
        }
        for (ty, places) in p.joins.iter().zip(joins) {
            if let Some((from, to)) = places
                && ty.scalar != Scalar::Bool
            {
                steps.extend(ends((from..=to, [i32::from(ty.width), 0])));
            }
        }
        let mut change = vec![[0; 2]; r.inside.len() + 1];
        steps.into_iter().for_each(|(at, n, times)| add(&mut change[at], n, times));
        let mut now = [0; 2];
        for step in change {
            add(&mut now, step, 1);
            r.taken.push(now);
            r.most = [r.most[0].max(now[0]), r.most[1].max(now[1])];
        }
        // The driver has some for its own lines, most where it is fullest.
        r.most[0] = (r.most[0] * 7 / 8).max(FREE * 64 / i32::from(p.wave));
        r
    }

    /// `joins`: per join its first and last place.
    fn walk(&mut self, p: &Clean, b: Body, inside: Option<usize>, joins: &mut [Option<(usize, usize)>]) {
        for (i, s) in p.body(b).iter().enumerate() {
            let at = self.inside.len();
            self.places[b.0 as usize][i] = at;
            self.inside.push(inside);
            // What is put in it in one turn may be for the next.
            let from = inside.map_or(at, |l| self.loops[l].first);
            let mut join = |j: Join| {
                let places = joins[j.0 as usize].get_or_insert((from, at));
                *places = (places.0.min(from), at);
            };
            match *s {
                Stmt::Let(v) | Stmt::Do(v) => {
                    self.made[v.0 as usize] = at;
                    if let Op::Join(j) = p.def(v).op {
                        join(j);
                    }
                    p.each_arg(v, |a| self.reads[a.0 as usize].push(at));
                }
                Stmt::Set(j, v) => {
                    join(j);
                    self.reads[v.0 as usize].push(at);
                }
                Stmt::If { when, then, other } => {
                    self.reads[when.0 as usize].push(at);
                    self.walk(p, then, inside, joins);
                    self.walk(p, other, inside, joins);
                }
                Stmt::Loop { body, .. } => {
                    let l = self.loops.len();
                    self.loops.push(Turns { first: at, last: at, round: inside });
                    self.walk(p, body, Some(l), joins);
                    self.loops[l].last = self.inside.len();
                    self.inside.push(inside);
                }
                _ => {}
            }
        }
    }

    /// The place of the line of `v`.
    pub fn made(&self, v: Value) -> usize {
        self.made[v.0 as usize]
    }

    /// The place of statement `i` of `b`.
    pub fn place(&self, b: Body, i: usize) -> usize {
        self.places[b.0 as usize][i]
    }

    /// Where a value made at `made` has to be kept for `reads`: all through a
    /// loop that reads it and does not make it.
    fn held(&self, made: usize, reads: &[usize]) -> Option<RangeInclusive<usize>> {
        let last = reads.iter().map(|&read| {
            let loops = std::iter::successors(self.inside[read], |&l| self.loops[l].round).map(|l| &self.loops[l]);
            loops.take_while(|l| made <= l.first).map(|l| l.last).fold(read, usize::max)
        });
        last.max().map(|last| made..=last)
    }

    /// Lets the first of `same` stand for all, made at `place`, unless some
    /// place gets fuller by it than there is room for. `other`: what is
    /// read in place of some operands.
    pub fn take(&mut self, p: &Clean, same: &[Value], place: usize, other: &HashMap<Value, Value>) -> bool {
        let first = same[0];
        let mut reads: HashMap<Value, Vec<usize>> = HashMap::default();
        let read = |a: Value| other.get(&a).copied().unwrap_or(a);
        for &v in same {
            p.each_arg(v, |a| {
                let of = reads.entry(read(a)).or_insert_with_key(|a| self.reads[a.0 as usize].clone());
                if let Some(n) = of.iter().position(|&at| at == self.made(v)) {
                    of.swap_remove(n);
                }
            });
        }
        p.each_arg(first, |a| reads.entry(read(a)).or_default().push(place));
        let all: Vec<usize> = same.iter().flat_map(|v| &self.reads[v.0 as usize]).copied().collect();

        let mut steps: Vec<(usize, Count, i32)> = vec![];
        let mut change = |held: Option<RangeInclusive<usize>>, v: Value, times: i32| {
            steps.extend(held.into_iter().flat_map(|x| ends((x, count(p, v)))).map(|(at, n, t)| (at, n, t * times)));
        };
        for &v in same {
            change(self.held(self.made(v), &self.reads[v.0 as usize]), v, -1);
        }
        change(self.held(place, &all), first, 1);
        for (&a, reads) in &reads {
            change(self.held(self.made(a), &self.reads[a.0 as usize]), a, -1);
            change(self.held(self.made(a), reads), a, 1);
        }
        steps.sort_unstable_by_key(|s| s.0);
        let mut now = [0; 2];
        let mut parts: Vec<(usize, usize, Count)> = vec![];
        for (n, &(at, more, times)) in steps.iter().enumerate() {
            add(&mut now, more, times);
            if let Some(next) = steps.get(n + 1).filter(|next| next.0 > at && now != [0; 2]) {
                parts.push((at, next.0, now));
            }
        }
        let fuller = |&(from, to, more): &(usize, usize, Count)| {
            let over = |n: &Count| (0..2).any(|k| more[k] > 0 && n[k] + more[k] > self.most[k]);
            more.iter().any(|&n| n > 0) && self.taken[from..to].iter().any(over)
        };
        if parts.iter().any(fuller) {
            return false;
        }
        for (from, to, more) in parts {
            self.taken[from..to].iter_mut().for_each(|n| add(n, more, 1));
        }
        for (a, reads) in reads {
            self.reads[a.0 as usize] = reads;
        }
        same.iter().for_each(|v| self.reads[v.0 as usize].clear());
        self.reads[first.0 as usize] = all;
        self.made[first.0 as usize] = place;
        true
    }
}

/// The place that needs `n` more registers, and the one that needs them no more.
fn ends((held, n): (RangeInclusive<usize>, Count)) -> [(usize, Count, i32); 2] {
    [(*held.start(), n, 1), (held.end() + 1, n, -1)]
}
