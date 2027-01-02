//! Lines that need their lane, where one of the pair may be off: as many as
//! follow each other go into one branch for each half.

use super::QUAD;
use super::make::{HALVES, Make, On};
use super::plan::{asks_quad, each_line_of};
use crate::clean::{Clean, Op, Stmt, Value, What};

/// How many lines read each value, those inside `lines` too.
pub(super) fn reads(p: &Clean, lines: &[Stmt]) -> Vec<u32> {
    let mut reads = vec![0; p.values.len()];
    for &s in lines {
        each_line_of(p, s, &mut |s| match s {
            Stmt::Let(v) | Stmt::Do(v) => p.each_arg(v, |a| reads[a.0 as usize] += 1),
            Stmt::Set(_, v) | Stmt::If { when: v, .. } => reads[v.0 as usize] += 1,
            _ => {}
        });
    }
    reads
}

impl Make<'_> {
    /// Where the lines end that go with line `at` into one branch for each
    /// half; `None` where that line needs none.
    pub(super) fn run_from(&self, lines: &[Stmt], at: usize) -> Option<usize> {
        let needs = |s: Stmt| match s {
            Stmt::Let(v) | Stmt::Do(v) => self.needs_its_lane(v),
            Stmt::If { .. } | Stmt::Loop { .. } => true,
            _ => false,
        };
        let mut end = None;
        for (n, &s) in lines.iter().enumerate().skip(at) {
            if n == at && !needs(s) || !self.plan.apart(self.old, s) {
                break;
            }
            if needs(s) {
                // One line alone is in step whatever it does.
                let line = n == at && matches!(s, Stmt::Let(_) | Stmt::Do(_));
                if !line && self.order.counts_apart(&lines[at..=n]) {
                    break;
                }
                end = Some(n + 1);
            }
        }
        end
    }

    /// Runs `lines` for each half where its lane is on. What both halves have
    /// the same of comes in front: a lane that is off has none to give.
    pub(super) fn run(&mut self, lines: &[Stmt], on: On) -> Result<(), String> {
        let old = self.old;
        if let Some(k) = lines.iter().position(|&s| self.is_asked_behind(lines, s)) {
            self.run(&lines[..k], on)?;
            if let Stmt::Do(v) = lines[k] {
                self.trace(v, on);
            }
            return self.run(&lines[k + 1..], on);
        }
        let mut own = Vec::with_capacity(lines.len());
        for &s in lines {
            match s {
                Stmt::Let(v) if self.plan.one[v.0 as usize] => self.line(v, on, false, true)?,
                _ => own.push(s),
            }
        }
        if own.is_empty() {
            return Ok(());
        }
        let mut quad = false;
        for &s in &own {
            each_line_of(old, s, &mut |s| {
                quad |= matches!(s, Stmt::Let(v) | Stmt::Do(v) if asks_quad(old, old.def(v).op));
            });
        }
        if quad {
            return Err(QUAD.into());
        }
        let inside = reads(old, &own);
        let more = |s: &Stmt| match *s {
            Stmt::Let(v) if self.reads[v.0 as usize] > inside[v.0 as usize] => Some(v),
            _ => None,
        };
        let more: Vec<Value> = own.iter().filter_map(more).collect();
        for h in HALVES {
            if on[h].is_none() {
                self.alone(&own, h, &mut Vec::new())?;
                continue;
            }
            let held: Vec<_> = more.iter().map(|&v| (v, self.join(old.ty(v)))).collect();
            self.where_on(on[h], |m| {
                m.alone(&own, h, &mut Vec::new())?;
                for &(v, to) in &held {
                    let new = m.of(v)[h];
                    m.set(to, new);
                }
                Ok(())
            })?;
            for (v, from) in held {
                let new = self.read(from);
                self.is_in(v, h, new);
            }
        }
        Ok(())
    }

    /// Whether `s` starts a ray whose walk is not all in `lines`. The query
    /// then has to have a ray wherever the walk comes by. Not of a scene that
    /// the lane picks: one that is off has no number to pick it with.
    fn is_asked_behind(&self, lines: &[Stmt], s: Stmt) -> bool {
        let Stmt::Do(v) = s else { return false };
        let Op::Access(a) = self.old.def(v).op else { return false };
        let a = self.old.access(a);
        let What::Trace(t) = a.what else { return false };
        let asks = |lines: &[Stmt]| {
            let mut asks = 0;
            for &s in lines {
                each_line_of(self.old, s, &mut |s| {
                    let (Stmt::Let(v) | Stmt::Do(v)) = s else { return };
                    asks += u32::from(match self.old.def(v).op {
                        Op::Proceed(q) | Op::Commit(q) | Op::Abort(q) | Op::Hit { query: q, .. } => q == t.query,
                        _ => false,
                    });
                });
            }
            asks
        };
        a.on.is_some_and(|on| on.index.is_none()) && asks(lines) < asks(self.old.body(self.old.main))
    }

    /// Starts the ray of both halves: that of a lane that is off meets nobody,
    /// and nobody asks for it.
    fn trace(&mut self, v: Value, on: On) {
        let d = *self.old.def(v);
        self.place = d.place;
        for h in HALVES {
            let new = self.copy(&d, h);
            if let (Some(on), Op::Access(id)) = (on[h], self.new.def(new).op)
                && let What::Trace(mut t) = self.new.access(id).what
            {
                let nobody = self.word(0);
                t.mask = self.select(on, t.mask, nobody);
                self.new.accesses[id.0 as usize].what = What::Trace(t);
            }
            self.lines.push(Stmt::Do(new));
        }
    }
}
