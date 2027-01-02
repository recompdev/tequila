//! One line of the console's program for both halves, or for one.

use super::crosses;
use super::make::{HALVES, Make, On};
use crate::clean::{Access, Def, Op, Query, Stmt, Trace, Value, What};

impl Make<'_> {
    /// `value`: some line may read what it gives.
    pub(super) fn line(&mut self, v: Value, on: On, whole: bool, value: bool) -> Result<(), String> {
        let d = *self.old.def(v);
        self.place = d.place;
        match d.op {
            // One wave of the card has the whole group: its lanes are in step
            // already, and only some of them come by here.
            Op::GroupBarrier { .. } if !whole && self.one_wave => self.effect(Op::GroupBarrier { meets: false }),
            Op::GroupBarrier { .. } | Op::DeviceBarrier => self.effect(d.op),
            op if crosses(op) => {
                let new = self.across(&d, on)?;
                self.is(v, new);
            }
            // The pair runs it, so at least one of its lanes does; and it does
            // nothing that a lane too many would show.
            _ if self.plan.one[v.0 as usize] => {
                let new = self.copy(&d, 0);
                self.lines.push(Stmt::Let(new));
                self.is(v, [new; 2]);
            }
            op if op.pure() || matches!(op, Op::Join(_)) => {
                let new = HALVES.map(|h| {
                    let new = self.copy(&d, h);
                    self.lines.push(Stmt::Let(new));
                    new
                });
                self.is(v, new);
            }
            // Where a lane may be off, `run` has it.
            _ => {
                let new = HALVES.map(|h| {
                    let new = self.copy(&d, h);
                    self.lines.push(if value { Stmt::Let(new) } else { Stmt::Do(new) });
                    new
                });
                self.is(v, new);
            }
        }
        Ok(())
    }

    /// Whether the line acts, or sees who else runs it: a lane that is off may
    /// not run it.
    pub(super) fn needs_its_lane(&self, v: Value) -> bool {
        let op = self.old.def(v).op;
        !op.pure() && !self.plan.one[v.0 as usize] && !crosses(op) && !is_meeting(op) && !matches!(op, Op::Join(_))
    }

    /// A line of a body that one half runs by itself.
    pub(super) fn line_of(&mut self, v: Value, half: usize, value: bool) {
        let d = *self.old.def(v);
        self.place = d.place;
        let new = if d.op == Op::LaneIndex {
            let me = self.make(Op::LaneIndex, d.ty, &[]);
            if half == 0 { me } else { self.u32(Op::IntAdd, me, super::HALF) }
        } else {
            let new = self.copy(&d, half);
            self.lines.push(if value { Stmt::Let(new) } else { Stmt::Do(new) });
            new
        };
        self.is_in(v, half, new);
    }

    fn effect(&mut self, op: Op) {
        let ty = crate::clean::Ty::U32;
        let v = self.add(op, ty, &[]);
        self.lines.push(Stmt::Do(v));
    }

    /// The same operation on what its operands are in one half.
    pub(super) fn copy(&mut self, d: &Def, half: usize) -> Value {
        let mut new = *d;
        for a in new.args.iter_mut().filter(|a| **a != Value::NONE) {
            *a = self.of(*a)[half];
        }
        let query = |q: Query| Query(2 * q.0 + half as u32);
        new.op = match d.op {
            Op::Join(j) => Op::Join(self.joins(j)[half]),
            Op::Proceed(q) => Op::Proceed(query(q)),
            Op::Commit(q) => Op::Commit(query(q)),
            Op::Abort(q) => Op::Abort(query(q)),
            Op::Hit { query: q, which, hit } => Op::Hit { query: query(q), which, hit },
            Op::Access(a) => {
                let mut a: Access = *self.old.access(a);
                a.each_value_mut(|v| *v = self.of(*v)[half]);
                if let What::Trace(Trace { query: q, .. }) = &mut a.what {
                    *q = query(*q);
                }
                self.new.accesses.push(a);
                Op::Access(crate::clean::AccessId(self.new.accesses.len() as u32 - 1))
            }
            op => op,
        };
        self.new.add(new)
    }
}

pub(super) fn is_meeting(op: Op) -> bool {
    matches!(op, Op::GroupBarrier { .. } | Op::DeviceBarrier)
}
