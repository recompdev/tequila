//! Pass 7: control flow to statements. The dominator tree gives the nesting: a
//! block that several ways reach stands after the statement that sends them
//! there. A loop is left by `Break` for the one place that follows it; what
//! other ways out do first is done inside, before the `Break`. Where a way has
//! no such text, [`gather`] mends the graph and the text is begun anew.

use super::Refused;
use super::gather::{Past, gather};
use super::lift::{Draft, DraftExit};
use crate::clean::{Body, Clean, Loop, Stmt};

struct Open {
    header: usize,
    name: Loop,
    follow: Option<usize>,
    /// What the place that follows leads to.
    behind: Vec<bool>,
}

struct Builder<'a> {
    d: &'a Draft,
    p: Clean,
    /// Ways into each block that do not go back.
    into: Vec<usize>,
    open: Vec<Open>,
}

pub fn structure(d: &Draft) -> Result<Clean, Refused> {
    let mut past = match text(d) {
        Ok(p) => return Ok(p),
        Err(past) => past,
    };
    let refused = |d: &Draft, p: Past| Refused::not_yet(place(d, p.to), "flow that does not nest");
    let mut d = d.clone();
    // Each turn takes one way one text further out.
    for _ in 0..4 * d.nodes.len() + 16 {
        if past.next == usize::MAX || !gather(&mut d, past)? {
            return Err(refused(&d, past));
        }
        match text(&d) {
            Ok(p) => return Ok(p),
            Err(next) => past = next,
        }
    }
    Err(refused(&d, past))
}

fn text(d: &Draft) -> Result<Clean, Past> {
    let g = &d.graph;
    let into = (0..d.nodes.len()).map(|n| g.before[n].iter().filter(|&&p| !g.goes_back(p, n)).count()).collect();
    let mut b = Builder { d, p: d.p.clone(), into, open: vec![] };
    let mut lines = vec![];
    b.block(0, None, &mut lines)?;
    b.p.bodies[0] = lines;
    Ok(b.p)
}

fn place(d: &Draft, n: usize) -> usize {
    d.nodes[n].lines.first().map_or(0, |l| match *l {
        Stmt::Let(v) | Stmt::Do(v) => d.p.def(v).place as usize,
        _ => 0,
    })
}

impl Builder<'_> {
    fn body(&mut self, lines: Vec<Stmt>) -> Body {
        self.p.bodies.push(lines);
        Body(self.p.bodies.len() as u32 - 1)
    }

    /// Writes block `n` and all it dominates. `next`: what runs when the text
    /// ends here, `None` for the end of the program.
    fn block(&mut self, n: usize, next: Option<usize>, out: &mut Vec<Stmt>) -> Result<(), Past> {
        let g = &self.d.graph;
        let looped = g.inner[n].filter(|&l| g.loops[l].header == n);
        let Some(l) = looped else { return self.inside(n, next, out) };
        let follow = self.follow(l, next);
        let name = Loop(l as u32);
        let behind = follow.map_or_else(|| vec![false; self.into.len()], |f| g.behind(f));
        // What several ways of the loop and what follows it lead to comes after.
        let later = |m: &usize| {
            let (l, own) = (&g.loops[l], g.above[*m]);
            self.into[*m] > 1 && Some(*m) != follow && behind[*m] && !l.has[*m] && l.has[own] && !self.later(*m)
        };
        let later: Vec<usize> = g.order.iter().copied().filter(later).collect();
        let after = |k: usize| later.get(k).copied().or(next);
        self.open.push(Open { header: n, name, follow, behind });
        let mut lines = vec![];
        self.inside(n, Some(n), &mut lines)?;
        self.open.pop();
        let body = self.body(lines);
        out.push(Stmt::Loop { name, body });
        match follow {
            Some(f) if Some(f) == after(0) => {}
            Some(f) if self.jump(f).is_none() && g.dominates(n, f) => self.block(f, after(0), out)?,
            Some(f) => self.go(n, f, after(0), out)?,
            None => {}
        }
        for (k, &m) in later.iter().enumerate() {
            self.block(m, after(k + 1), out)?;
        }
        Ok(())
    }

    /// Whether `n` is written after one of the open loops.
    fn later(&self, n: usize) -> bool {
        self.open.iter().any(|o| o.follow == Some(n) || o.behind[n] && !self.d.graph.loops[o.name.0 as usize].has[n])
    }

    fn inside(&mut self, n: usize, next: Option<usize>, out: &mut Vec<Stmt>) -> Result<(), Past> {
        let g = &self.d.graph;
        out.extend(&self.d.nodes[n].lines);
        let met = |m: usize| {
            m != n && g.above[m] == n && self.into[m] > 1 && !self.later(m)
        };
        let met: Vec<usize> = g.order.iter().copied().filter(|&m| met(m)).collect();
        let after = |k: usize| met.get(k).copied().or(next);
        match self.d.nodes[n].exit {
            DraftExit::All(t) => {
                self.sets(n, t, out);
                self.go(n, t, after(0), out)?;
            }
            DraftExit::Split { when, yes, no } => {
                let mut arms = [vec![], vec![]];
                for (lines, t) in arms.iter_mut().zip([yes, no]) {
                    self.sets(n, t, lines);
                    self.go(n, t, after(0), lines)?;
                }
                let [then, other] = arms;
                let (then, other) = (self.body(then), self.body(other));
                out.push(Stmt::If { when, then, other });
            }
            DraftExit::End if after(0).is_none() => {}
            DraftExit::End => out.push(Stmt::Return),
        }
        for (k, &m) in met.iter().enumerate() {
            self.block(m, after(k + 1), out)?;
        }
        Ok(())
    }

    fn sets(&self, from: usize, to: usize, out: &mut Vec<Stmt>) {
        let own = self.d.nodes[from].sets.iter().filter(|s| s.0 == to);
        out.extend(own.map(|s| Stmt::Set(s.1, s.2)));
    }

    /// The statement that leads to `t` in the innermost loop. No text leaves two
    /// at once.
    fn jump(&self, t: usize) -> Option<Stmt> {
        match self.open.last()? {
            o if o.header == t => Some(Stmt::Continue(o.name)),
            o if o.follow == Some(t) => Some(Stmt::Break(o.name)),
            _ => None,
        }
    }

    fn go(&mut self, from: usize, t: usize, next: Option<usize>, out: &mut Vec<Stmt>) -> Result<(), Past> {
        if Some(t) == next {
            return Ok(());
        }
        if let Some(s) = self.jump(t) {
            out.push(s);
            return Ok(());
        }
        let node = &self.d.nodes[t];
        if node.exit == DraftExit::End && node.lines.is_empty() {
            if next.is_some() {
                out.push(Stmt::Return);
            }
            return Ok(());
        }
        if self.into[t] == 1 && !self.d.graph.goes_back(from, t) {
            return self.block(t, next, out);
        }
        let g = &self.d.graph;
        let has = |o: &&Open, n: usize| g.loops[o.name.0 as usize].has[n];
        // Out of a loop the text goes on with what follows it. The way there is
        // the first line outside, which may be part of the loop's text.
        if let Some(o) = self.open.last().filter(|o| !has(o, t)) {
            let mut way = (from, t);
            while !has(&o, way.0) {
                way = (g.above[way.0], way.0);
            }
            return Err(Past { from: way.0, to: way.1, next: o.follow.unwrap_or(usize::MAX) });
        }
        Err(Past { from, to: t, next: next.unwrap_or(usize::MAX) })
    }

    /// The place after a loop: the first one all its ways out come to.
    fn follow(&self, l: usize, next: Option<usize>) -> Option<usize> {
        let g = &self.d.graph;
        let has = &g.loops[l].has;
        let mut targets: Vec<usize> =
            (0..has.len()).filter(|&b| has[b]).flat_map(|b| g.after[b].iter().copied()).filter(|&t| !has[t]).collect();
        targets.sort_unstable();
        targets.dedup();
        // In the loop round this one, if any way stays there.
        if let Some(outer) = g.loops[l].outer
            && targets.iter().any(|&t| g.loops[outer].has[t])
        {
            targets.retain(|&t| g.loops[outer].has[t]);
        }
        if let Some(t) = next.filter(|t| targets.contains(t)) {
            return Some(t);
        }
        let all: Vec<Vec<bool>> = targets.iter().map(|&t| g.behind(t)).collect();
        let common = g.order.iter().copied().find(|&b| !all.is_empty() && all.iter().all(|r| r[b]));
        common.or(targets.last().copied())
    }
}

#[cfg(test)]
#[path = "structure_tests.rs"]
mod tests;
