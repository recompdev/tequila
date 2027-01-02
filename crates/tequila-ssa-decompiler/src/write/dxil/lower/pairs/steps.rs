// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Where the group has to meet so that two halves of a wave give what the wave
//! gives in step.

use super::order::{Order, Touched};
use super::plan::each_line_of;
use crate::clean::{Body, Op, Stmt};

/// In front of which line of a body, and whether something was stored outside of
/// group memory that is to be seen behind it.
pub(super) type Meeting = (Body, usize, bool);

impl Order<'_> {
    /// The meetings that keep the order of all lines the other half may see, the
    /// last one of a body first. `None`: one would have to stand in a loop that
    /// lanes leave one by one, or does already.
    pub fn meetings(&self) -> Option<Vec<Meeting>> {
        let mut found = Vec::new();
        let all = !self.plan().leaves;
        self.body(self.p.main, &mut Vec::new(), all, &mut found)?;
        found.sort_by_key(|&(b, at, _)| std::cmp::Reverse((b.0, at)));
        Some(found)
    }

    /// `all`: every lane of the group comes by this body.
    fn body(&self, b: Body, touched: &mut Vec<Touched>, all: bool, found: &mut Vec<Meeting>) -> Option<()> {
        for (at, &s) in self.p.body(b).iter().enumerate() {
            if let Some(m) = found.iter_mut().find(|m| (m.0, m.1) == (b, at)) {
                m.2 |= stored(touched);
                touched.clear();
            }
            let inner = match s {
                Stmt::If { then, other, .. } => vec![then, other],
                Stmt::Loop { body, .. } => vec![body],
                s if self.is_meeting(s) => {
                    touched.clear();
                    continue;
                }
                _ => vec![],
            };
            if inner.is_empty() || !self.meets_in(s) && self.in_step(s) {
                // The lines of a branch or a loop, as one: the group meets in front.
                let now = self.touched_by(s);
                if now.iter().any(|&n| touched.iter().any(|&t| self.collide(t, n))) {
                    found.push((b, at, stored(touched)));
                    touched.clear();
                }
                now.into_iter().for_each(|n| if !touched.contains(&n) { touched.push(n) });
                continue;
            }
            match s {
                Stmt::If { when, then, other } if all && self.plan().one[when.0 as usize] => {
                    let mut o = touched.clone();
                    self.body(then, touched, all, found)?;
                    self.body(other, &mut o, all, found)?;
                    o.retain(|t| !touched.contains(t));
                    touched.append(&mut o);
                }
                // One arm behind the other.
                Stmt::If { then, other, .. } => {
                    self.body(then, touched, false, found)?;
                    self.body(other, touched, false, found)?;
                }
                // Twice: a turn sees what the one before it did.
                Stmt::Loop { name, body } if all && !self.plan().wide[name.0 as usize] => {
                    self.body(body, touched, all, found)?;
                    self.body(body, touched, all, found)?;
                }
                _ => return None,
            }
        }
        Some(())
    }

    fn is_meeting(&self, s: Stmt) -> bool {
        matches!(s, Stmt::Let(v) | Stmt::Do(v) if self.p.def(v).op == Op::GroupBarrier { meets: true })
    }

    fn meets_in(&self, s: Stmt) -> bool {
        let mut meets = false;
        each_line_of(self.p, s, &mut |s| meets |= self.is_meeting(s));
        meets
    }

    fn touched_by(&self, s: Stmt) -> Vec<Touched> {
        let mut all = Vec::new();
        each_line_of(self.p, s, &mut |s| {
            if let Stmt::Let(v) | Stmt::Do(v) = s
                && let Op::Access(a) = self.p.def(v).op
                && let Some(now) = self.touches(a, v)
                && !all.contains(&now)
            {
                all.push(now);
            }
        });
        all
    }
}

fn stored(touched: &[Touched]) -> bool {
    touched.iter().any(Touched::stored_outside)
}
