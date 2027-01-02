//! The new flow made plain: ways no lane takes go, a flag that only says which
//! way was taken goes with them.

use super::*;

impl Writer<'_> {
    /// Where one way alone into node `n` goes on through `yes`, it does so by
    /// itself, and the others go to `no` behind it: no variable says which.
    pub(super) fn straight(&mut self, n: usize, yes: usize, no: usize) {
        if self.g.rank[n] == usize::MAX || !self.nodes[n].sets.is_empty() {
            return;
        }
        let DraftExit::Split { when, yes: a, no: b } = self.nodes[n].exit else { return };
        let Op::Join(asked) = self.p.def(when).op else { return };
        let ways: Vec<(usize, Value)> = self.g.before[n]
            .iter()
            .filter_map(|&p| self.nodes[p].sets.iter().find(|s| s.0 == n && s.1 == asked).map(|s| (p, s.2)))
            .collect();
        let known: Vec<(usize, u32)> = ways.iter().filter_map(|&(p, x)| Some((p, self.p.constant(x)?))).collect();
        let [(through, _)] = known.iter().filter(|w| w.1 != 0).copied().collect::<Vec<_>>()[..] else { return };
        let joins: Option<Vec<Join>> = self.nodes[n]
            .lines
            .iter()
            .map(|s| if let Stmt::Let(x) = *s && let Op::Join(j) = self.p.def(x).op { Some(j) } else { None })
            .collect();
        let Some(joins) = joins.filter(|j| j.contains(&asked)) else { return };
        if (a, b) != (yes, no) || known.len() != self.g.before[n].len() || self.nodes[no].sets.iter().any(|s| s.0 == no) {
            return;
        }
        for (p, _) in known {
            let to = if p == through { yes } else { no };
            let mut kept = vec![];
            for (t, j, x) in std::mem::take(&mut self.nodes[p].sets) {
                match (t == n, j == asked) {
                    (false, _) => kept.push((t, j, x)),
                    (true, true) => {}
                    (true, false) if p == through => self.nodes[yes].sets.push((no, j, x)),
                    (true, false) => kept.push((no, j, x)),
                }
            }
            retarget(&mut self.nodes[p], n, to);
            self.nodes[p].sets = kept;
        }
        let mut lines = std::mem::take(&mut self.nodes[n].lines);
        lines.retain(|s| !matches!(*s, Stmt::Let(x) if x == when));
        debug_assert_eq!(lines.len() + 1, joins.len());
        self.nodes[no].lines.splice(0..0, lines);
    }

    /// Works out what the answers make known, until nothing more is.
    pub(super) fn settle(&mut self) -> Result<(), Refused> {
        loop {
            for n in 0..self.nodes.len() {
                let DraftExit::Split { when, yes, no } = self.nodes[n].exit else { continue };
                if let Some(is) = self.p.constant(when) {
                    let (to, not) = if is != 0 { (yes, no) } else { (no, yes) };
                    self.nodes[n].exit = DraftExit::All(to);
                    if to != not {
                        self.nodes[n].sets.retain(|s| s.0 == to);
                    }
                }
            }
            self.g = self.graph()?;
            for n in 0..self.nodes.len() {
                if self.g.rank[n] == usize::MAX {
                    self.nodes[n] = DraftNode::default();
                }
            }
            let single = self.single();
            let arms = self.arms();
            if !self.known() && !single && !arms {
                return Ok(());
            }
        }
    }

    /// Where the way asked for a hit already, the answer is known.
    pub(super) fn arms(&mut self) -> bool {
        let asks: Vec<(usize, Value, usize, usize)> = (0..self.nodes.len())
            .filter_map(|n| match self.nodes[n].exit {
                DraftExit::Split { when, yes, no } if self.g.rank[n] != usize::MAX => {
                    let d = self.p.def(when);
                    let (when, yes, no) = if d.op == Op::BoolNot { (d.args[0], no, yes) } else { (when, yes, no) };
                    let any = matches!(self.p.def(when).op, Op::Hit { hit: Hit::Any, .. });
                    any.then_some((n, when, yes, no))
                }
                _ => None,
            })
            .collect();
        let mut changed = false;
        for (n, when, yes, no) in asks {
            for (arm, is) in [(yes, 1), (no, 0)] {
                if yes == no || self.g.before[arm] != [n] {
                    continue;
                }
                let known = self.constant(is, Scalar::Bool);
                let below: Vec<usize> = self.g.order.iter().copied().filter(|&m| self.g.dominates(arm, m)).collect();
                for m in below {
                    changed |= self.told(m, when, known);
                }
            }
        }
        changed
    }

    /// Reads `known` for `when` in node `m`, and the arm of a choice by it.
    pub(super) fn told(&mut self, m: usize, when: Value, known: Value) -> bool {
        let yes = self.p.constant(known) == Some(1);
        let mut changed = false;
        let mut node = std::mem::take(&mut self.nodes[m]);
        let mut read = |p: &Clean, x: &mut Value| {
            let old = *x;
            while *x != Value::NONE {
                let d = p.def(*x);
                *x = match d.op {
                    _ if *x == when => known,
                    Op::Select if d.args[0] == when => d.args[if yes { 1 } else { 2 }],
                    _ => break,
                };
            }
            changed |= *x != old;
        };
        for s in &node.lines {
            let (Stmt::Let(v) | Stmt::Do(v)) = *s else { continue };
            let mut d = *self.p.def(v);
            d.args.iter_mut().for_each(|a| read(&self.p, a));
            self.p.values[v.0 as usize] = d;
            if let Op::Access(a) = d.op {
                let mut access = *self.p.access(a);
                access.each_value_mut(|a| read(&self.p, a));
                self.p.accesses[a.0 as usize] = access;
            }
        }
        node.sets.iter_mut().for_each(|s| read(&self.p, &mut s.2));
        if let DraftExit::Split { when, .. } = &mut node.exit {
            read(&self.p, when);
        }
        self.nodes[m] = node;
        changed
    }

    /// Lines that are another value now.
    pub(super) fn known(&mut self) -> bool {
        let mut other = HashMap::default();
        for n in self.g.order.clone() {
            let mut lines = vec![];
            for s in std::mem::take(&mut self.nodes[n].lines) {
                if let Stmt::Let(x) = s {
                    let d = *self.p.def(x);
                    let args: Vec<Value> = d.args.iter().take_while(|&&a| a != Value::NONE).copied().collect();
                    self.now = vec![];
                    if let Some(same) = self.folded(d.op, d.ty, &args).filter(|&same| same != x) {
                        lines.append(&mut self.now);
                        other.insert(x, same);
                        continue;
                    }
                }
                lines.push(s);
            }
            self.nodes[n].lines = lines;
        }
        self.exchange(&other);
        !other.is_empty()
    }

    /// Reads another value everywhere for each of `other`.
    pub(super) fn exchange(&mut self, other: &HashMap<Value, Value>) {
        let last = |mut v: Value| {
            while let Some(&w) = other.get(&v) {
                v = w;
            }
            v
        };
        for node in &mut self.nodes {
            node.lines.retain(|s| !matches!(*s, Stmt::Let(x) if other.contains_key(&x)));
            node.sets.iter_mut().for_each(|s| s.2 = last(s.2));
            if let DraftExit::Split { when, .. } = &mut node.exit {
                *when = last(*when);
            }
        }
        for d in &mut self.p.values {
            d.args.iter_mut().filter(|a| **a != Value::NONE).for_each(|a| *a = last(*a));
        }
        for a in &mut self.p.accesses {
            a.each_value_mut(|v| *v = last(*v));
        }
    }

    /// A join that one way alone fills is that way's number.
    pub(super) fn single(&mut self) -> bool {
        let mut any = false;
        loop {
            let mut sets: HashMap<Join, Vec<Value>> = HashMap::default();
            for n in &self.nodes {
                for &(_, j, x) in &n.sets {
                    sets.entry(j).or_default().push(x);
                }
            }
            let mut other: HashMap<Value, Value> = HashMap::default();
            let mut homes: HashMap<Value, usize> = HashMap::default();
            for (n, node) in self.nodes.iter().enumerate() {
                homes.extend(node.lines.iter().filter_map(|s| if let Stmt::Let(x) = *s { Some((x, n)) } else { None }));
            }
            let broken: HashSet<Join> = self.broken.iter().map(|b| b.0).collect();
            for (n, node) in self.nodes.iter().enumerate() {
                for s in &node.lines {
                    let Stmt::Let(x) = *s else { continue };
                    let Op::Join(j) = self.p.def(x).op else { continue };
                    let Some([one, rest @ ..]) = sets.get(&j).map(|s| &s[..]) else { continue };
                    let home = |v: Value| homes.get(&v).copied();
                    let broken = broken.contains(&j);
                    // Every way that is left brings something.
                    let whole = self.g.before[n].iter().all(|&p| self.nodes[p].sets.iter().any(|s| (s.0, s.1) == (n, j)));
                    if (!broken || whole) && rest.iter().all(|r| r == one) && *one != x && home(*one).is_none_or(|h| self.g.dominates(h, n)) {
                        other.insert(x, *one);
                    }
                }
            }
            if other.is_empty() {
                return any;
            }
            any = true;
            self.exchange(&other);
            let gone: HashSet<Join> =
                other.keys().filter_map(|&x| if let Op::Join(j) = self.p.def(x).op { Some(j) } else { None }).collect();
            for node in &mut self.nodes {
                node.sets.retain(|s| !gone.contains(&s.1));
            }
        }
    }
}
