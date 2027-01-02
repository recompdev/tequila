//! Which lines every lane of a wave runs together: there each lane that was
//! started can be read by another.

use crate::clean::{Body, Clean, Loop, Stmt};

/// For each value that has a line, whether the whole wave comes to it. The
/// last wave of a group may have been started with fewer lanes.
pub(crate) fn together(p: &Clean) -> Vec<bool> {
    let mut walk = Walk { p, whole: vec![false; p.values.len()], broken: Vec::new(), left: false };
    walk.body(p.main, true);
    walk.whole
}

struct Walk<'a> {
    p: &'a Clean,
    whole: Vec<bool>,
    /// Loops around the line that some lanes have left alone.
    broken: Vec<Loop>,
    /// Some lanes have left the program alone.
    left: bool,
}

impl Walk<'_> {
    /// `whole`: every lane comes to its start, or none; the answer is the same
    /// of its end.
    fn body(&mut self, b: Body, mut whole: bool) -> bool {
        let p = self.p;
        for &line in p.body(b) {
            match line {
                Stmt::Let(v) | Stmt::Do(v) => self.whole[v.0 as usize] = whole,
                Stmt::Set(..) => {}
                Stmt::If { when, then, other } => {
                    let as_one = whole && p.def(when).uniform;
                    let ends = self.body(then, as_one) & self.body(other, as_one);
                    whole = if as_one { ends } else { whole && !leaves(p, then) && !leaves(p, other) };
                }
                Stmt::Loop { name, body } => {
                    self.body(body, whole);
                    // Some go round without the others: so from the start.
                    if whole && (self.left || !self.broken.is_empty()) {
                        self.body(body, false);
                    }
                    self.broken.retain(|&l| l != name);
                    whole &= !self.left && self.broken.is_empty();
                }
                Stmt::Break(l) => {
                    if !whole {
                        self.broken.push(l);
                    }
                    return whole;
                }
                Stmt::Continue(_) => return whole,
                Stmt::Return => {
                    self.left |= !whole;
                    return whole;
                }
                // It goes on, and is counted where helper lanes are.
                Stmt::Kill if p.helpers => {}
                Stmt::Kill => {
                    self.left |= !whole;
                    whole = false;
                }
            }
        }
        whole
    }
}

/// Whether a lane that comes into `b` may not come to its end.
fn leaves(p: &Clean, b: Body) -> bool {
    p.body(b).iter().any(|&line| goes(p, line))
}

/// Whether a lane that comes to `line` may not come behind it.
pub(crate) fn goes(p: &Clean, line: Stmt) -> bool {
    fn out(p: &Clean, line: Stmt, inside: &mut Vec<Loop>) -> bool {
        let any = |b: Body, inside: &mut Vec<Loop>| p.body(b).iter().any(|&line| out(p, line, inside));
        match line {
            Stmt::If { then, other, .. } => any(then, inside) || any(other, inside),
            Stmt::Loop { name, body } => {
                inside.push(name);
                let out = any(body, inside);
                inside.pop();
                out
            }
            Stmt::Break(l) | Stmt::Continue(l) => !inside.contains(&l),
            Stmt::Return => true,
            Stmt::Kill => !p.helpers,
            Stmt::Let(_) | Stmt::Do(_) | Stmt::Set(..) => false,
        }
    }
    out(p, line, &mut Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Compare, Input, Op, Ty, Value};

    /// Marks a line to ask about.
    fn mark(b: &mut Build, marks: &mut Vec<Value>) {
        let zero = b.u32(0);
        marks.push(b.make(Op::Not, Ty::U32, &[zero]));
    }

    /// The answers for the marks of a program, which gets a condition that is
    /// one for the wave and one that is not.
    fn asked(f: impl FnOnce(&mut Build, [Value; 2], &mut Vec<Value>)) -> Vec<bool> {
        let mut b = Build::new([64, 1, 1]);
        let n = b.input(Input::GroupIndex, Ty::U32);
        let word = b.input(Input::RootConstant { slot: 0, word: 0 }, Ty::U32);
        let one = b.u32(1);
        let [same, own] = [word, n].map(|x| b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[x, one]));
        b.p.values[same.0 as usize].uniform = true;
        let mut marks = Vec::new();
        f(&mut b, [same, own], &mut marks);
        let p = b.finish();
        let whole = together(&p);
        marks.iter().map(|v| whole[v.0 as usize]).collect()
    }

    #[test]
    fn an_arm_is_whole_where_the_wave_chooses_as_one() {
        let answers = asked(|b, [same, own], marks| {
            b.choose(same, |b| mark(b, marks), |_| {});
            b.choose(own, |b| mark(b, marks), |_| {});
            mark(b, marks);
            b.choose(same, |b| b.line(Stmt::Return), |_| {});
            mark(b, marks);
            b.choose(own, |b| b.line(Stmt::Return), |_| {});
            mark(b, marks);
        });
        assert_eq!(answers, [true, false, true, true, false]);
    }

    #[test]
    fn a_loop_is_whole_until_a_lane_leaves_it_alone() {
        let turns = |which: usize| {
            asked(move |b, when, marks| {
                b.turns(|b, name| {
                    mark(b, marks);
                    b.choose(when[which], |b| b.line(Stmt::Break(name)), |_| {});
                    mark(b, marks);
                });
                mark(b, marks);
            })
        };
        assert_eq!(turns(0), [true; 3]);
        // After the loop they are together again.
        assert_eq!(turns(1), [false, false, true]);
    }

    #[test]
    fn a_lane_that_waits_for_the_next_turn_comes_back() {
        let answers = asked(|b, [same, own], marks| {
            b.turns(|b, name| {
                mark(b, marks);
                b.choose(same, |b| b.line(Stmt::Break(name)), |_| {});
                b.choose(own, |b| b.line(Stmt::Continue(name)), |_| {});
                mark(b, marks);
            });
        });
        assert_eq!(answers, [true, false]);
    }
}
