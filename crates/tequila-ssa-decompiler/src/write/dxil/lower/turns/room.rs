//! What one way of a walk carries: the places the ways out hang on, and of the
//! values those alone that a later line reads. A turn has thousands of values
//! and few of them live at one line, and each `if` copies a way.
//!
//! The values share the room the way registers are shared in a scan of live
//! ranges in line order (Poletto and Sarkar, Linear Scan Register Allocation,
//! <https://doi.org/10.1145/330249.330250>): a value read in a loop that stands
//! after it lives to the end of that loop. What a value leaves behind when it is
//! dead no line reads, so it takes no part in whether a loop inside still grows.

use super::walk::NO;
use crate::clean::{Body, Clean, Op, Stmt, Value};

#[derive(Default)]
pub(super) struct Room {
    /// Where each value is in a way; [`NO`]: no line reads it.
    pub at: Vec<u32>,
    /// The places come first, each by its number, then the values.
    pub size: usize,
    /// The body of each loop inside, with where the values are that live there
    /// when it begins.
    pub live: Vec<(Body, Vec<u32>)>,
}

/// The lines of a turn in order, and which is the last to read each value.
struct Lines<'a> {
    p: &'a Clean,
    values: &'a [u32],
    joins: &'a [u32],
    idle: &'a [bool],
    /// The line that makes each value and the last that reads it, from 1.
    made: Vec<u32>,
    read: Vec<u32>,
    line: u32,
    /// The loops round the line: where each begins, and the values from before
    /// it that are read in it.
    round: Vec<(u32, Vec<Value>)>,
    marks: Vec<(u32, Mark)>,
}

#[derive(Clone, Copy)]
enum Mark {
    Makes(Value),
    Loop(Body),
}

impl Room {
    /// `values` and `joins`: the numbers of those that matter; `kept`: how many
    /// joins that are; `idle`: the bodies no walk goes through.
    pub fn of(p: &Clean, body: Body, values: &[u32], joins: &[u32], kept: usize, idle: &[bool]) -> Self {
        let none = vec![0; values.len()];
        let mut l = Lines { p, values, joins, idle, made: none.clone(), read: none, line: 0, round: Vec::new(), marks: Vec::new() };
        l.body(body);
        let mut room = Room { at: vec![NO; values.len()], size: kept, live: Vec::new() };
        // Who has each place behind the joins, and the free ones.
        let (mut has, mut free): (Vec<Option<Value>>, Vec<usize>) = (Vec::new(), Vec::new());
        for &(line, mark) in &l.marks {
            // A line reads before it writes.
            for (n, who) in has.iter_mut().enumerate() {
                if who.is_some_and(|v| l.read[v.0 as usize] <= line) {
                    *who = None;
                    free.push(n);
                }
            }
            match mark {
                Mark::Makes(v) if l.read[v.0 as usize] > line => {
                    let n = free.pop().unwrap_or_else(|| {
                        has.push(None);
                        has.len() - 1
                    });
                    has[n] = Some(v);
                    room.at[v.0 as usize] = (kept + n) as u32;
                }
                Mark::Makes(_) => {}
                Mark::Loop(b) => {
                    let live = has.iter().enumerate().filter(|h| h.1.is_some()).map(|h| (kept + h.0) as u32);
                    room.live.push((b, live.collect()));
                }
            }
        }
        room.size += has.len();
        room
    }
}

impl Lines<'_> {
    fn body(&mut self, b: Body) {
        for &line in self.p.body(b) {
            self.line += 1;
            match line {
                Stmt::Let(v) if self.values[v.0 as usize] != NO => {
                    self.made_of(v);
                    self.made[v.0 as usize] = self.line;
                    self.marks.push((self.line, Mark::Makes(v)));
                }
                Stmt::Set(j, v) if self.joins[j.0 as usize] != NO => self.reads(v),
                Stmt::If { when, then, other } if !self.idle[then.0 as usize] || !self.idle[other.0 as usize] => {
                    self.reads(when);
                    self.body(then);
                    self.body(other);
                }
                Stmt::Loop { body, .. } if !self.idle[body.0 as usize] => {
                    self.marks.push((self.line, Mark::Loop(body)));
                    self.round.push((self.line, Vec::new()));
                    self.body(body);
                    self.line += 1;
                    let (_, through) = self.round.pop().expect("the loop put there");
                    through.iter().for_each(|v| self.read[v.0 as usize] = self.line);
                }
                _ => {}
            }
        }
    }

    /// What the line that makes `v` reads: its operands, and for a mask of one
    /// bit the word behind it, as `View::lowest` finds it.
    fn made_of(&mut self, v: Value) {
        let p = self.p;
        p.each_arg(v, |a| self.reads(a));
        if !matches!(p.def(v).op, Op::And | Op::Xor) {
            return;
        }
        p.each_arg(v, |mut a| {
            loop {
                let d = p.def(a);
                a = match d.op {
                    Op::Not | Op::Bits | Op::LowestBit => d.args[0],
                    Op::ShiftLeft | Op::BitMask => d.args[1],
                    Op::And if p.constant(d.args[0]).is_some() => d.args[1],
                    Op::And => d.args[0],
                    _ => return,
                };
                self.reads(a);
            }
        });
    }

    fn reads(&mut self, v: Value) {
        let (n, line) = (v.0 as usize, self.line);
        self.read[n] = line;
        // The next turn of a loop reads it again.
        let made = self.made[n];
        if made != 0 && let Some(outer) = self.round.iter_mut().find(|r| r.0 > made) {
            outer.1.push(v);
        }
    }
}
