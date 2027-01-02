//! Pass 3: values in place of registers. A graph whose lines read and write
//! registers gets one number per write, and a joined one where ways meet.

use super::Refused;
use super::registers::Reg;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Num(pub u32);

/// Not numbered: nothing reads it on that way.
pub const NEVER: Num = Num(u32::MAX);

#[derive(Debug, Clone, Default)]
pub struct Line {
    pub reads: Vec<(Reg, Num)>,
    pub writes: Vec<(Reg, Num)>,
    /// What it writes are the numbers it reads, in their order.
    pub copies: bool,
}

impl Line {
    pub fn new(reads: impl IntoIterator<Item = Reg>, writes: impl IntoIterator<Item = Reg>) -> Self {
        let all = |r: &mut dyn Iterator<Item = Reg>| r.map(|r| (r, NEVER)).collect();
        Line { reads: all(&mut reads.into_iter()), writes: all(&mut writes.into_iter()), copies: false }
    }

    pub fn read(&self, r: Reg) -> Option<Num> {
        self.reads.iter().find(|x| x.0 == r).map(|x| x.1)
    }

    pub fn write(&self, r: Reg) -> Option<Num> {
        self.writes.iter().find(|x| x.0 == r).map(|x| x.1)
    }
}

#[derive(Debug, Clone)]
pub struct Phi {
    pub reg: Reg,
    pub num: Num,
    /// One per way in, in the order of [`Graph::before`].
    pub args: Vec<Num>,
}

/// Where a number comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The register holds it when the program starts.
    Entry(Reg),
    Line { block: usize, line: usize },
    Phi { block: usize, phi: usize },
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub lines: Vec<Vec<Line>>,
    pub after: Vec<Vec<usize>>,
    pub before: Vec<Vec<usize>>,
    /// Reachable blocks, each before those it leads to, loops aside.
    pub order: Vec<usize>,
    /// Place in `order`, `usize::MAX` where nothing leads.
    pub rank: Vec<usize>,
    /// The last block every way here passes.
    pub above: Vec<usize>,
    pub loops: Vec<Loop>,
    /// The innermost loop a block is in.
    pub inner: Vec<Option<usize>>,
    pub phis: Vec<Vec<Phi>>,
    pub origin: Vec<Origin>,
    /// The ways into a block that do not lead back to the start of a loop:
    /// [`Graph::before`] without those, asked once for all who walk forward.
    forward: Vec<Vec<usize>>,
}

/// Blocks that lead back to a header every way into them passes.
#[derive(Debug, Clone)]
pub struct Loop {
    pub header: usize,
    pub has: Vec<bool>,
    /// The loop round this one.
    pub outer: Option<usize>,
}

impl Graph {
    /// Numbers `lines`. The first block must have no way in.
    pub fn new(lines: Vec<Vec<Line>>, after: Vec<Vec<usize>>) -> Result<Self, Refused> {
        let n = lines.len();
        let mut order = order(&after);
        let mut rank = vec![usize::MAX; n];
        order.iter().enumerate().for_each(|(i, &b)| rank[b] = i);
        let mut before = vec![Vec::new(); n];
        for &b in &order {
            after[b].iter().for_each(|&s| before[s].push(b));
        }
        if !before[0].is_empty() {
            return Err(Refused::not_yet(0, "a loop that starts with the program"));
        }
        let above = dominators(&order, &rank, &before);
        let (loops, inner) = loops(&order, &rank, &above, &before)?;
        order = whole_loops(&order, &before, &above, &loops, &inner);
        order.iter().enumerate().for_each(|(i, &b)| rank[b] = i);
        let phis = vec![Vec::new(); n];
        let mut g = Graph { lines, after, before, order, rank, above, loops, inner, phis, origin: vec![], forward: vec![] };
        g.forward = (0..n).map(|b| g.before[b].iter().copied().filter(|&p| !g.goes_back(p, b)).collect()).collect();
        g.number();
        Ok(g)
    }

    /// The same without the lines: who has made values of them asks for the flow
    /// alone, and for where a number comes from.
    pub fn without_lines(&self) -> Graph {
        Graph {
            lines: vec![],
            after: self.after.clone(),
            before: self.before.clone(),
            order: self.order.clone(),
            rank: self.rank.clone(),
            above: self.above.clone(),
            loops: self.loops.clone(),
            inner: self.inner.clone(),
            phis: self.phis.clone(),
            origin: self.origin.clone(),
            forward: self.forward.clone(),
        }
    }

    pub fn dominates(&self, a: usize, b: usize) -> bool {
        dominates(&self.above, a, b)
    }

    /// Whether the edge leads back to the start of a loop.
    pub fn goes_back(&self, from: usize, to: usize) -> bool {
        self.dominates(to, from)
    }

    /// The blocks a block leads to, itself among them, loops aside.
    pub fn behind(&self, from: usize) -> Vec<bool> {
        let mut all = vec![false; self.after.len()];
        all[from] = true;
        for &n in &self.order {
            all[n] |= self.forward[n].iter().any(|&p| all[p]);
        }
        all
    }

    /// The loops `from` is in and `to` is not, the innermost first.
    pub fn left(&self, from: usize, to: usize) -> impl Iterator<Item = usize> + '_ {
        let around = |l: usize| self.loops[l].outer;
        std::iter::successors(self.inner[from], move |&l| around(l)).take_while(move |&l| !self.loops[l].has[to])
    }

    /// The block a number is made in.
    pub fn home(&self, n: Num) -> usize {
        match self.origin[n.0 as usize] {
            Origin::Entry(_) => 0,
            Origin::Line { block, .. } | Origin::Phi { block, .. } => block,
        }
    }

    fn number(&mut self) {
        let all = self.lines.iter().flatten().flat_map(|l| l.reads.iter().chain(&l.writes));
        let regs = 1 + all.map(|r| r.0.0 as usize).max().unwrap_or(0);
        let live_in = self.live(regs);
        let mut out: Vec<Vec<Num>> = vec![Vec::new(); self.lines.len()];
        for &b in &self.order.clone() {
            let mut now = vec![NEVER; regs];
            if let [p] = self.before[b][..] {
                now.clone_from(&out[p]);
            }
            for r in (0..regs).filter(|&r| live_in[b][r / 64] >> (r % 64) & 1 == 1) {
                let reg = Reg(r as u16);
                match self.before[b].len() {
                    0 => now[r] = self.new_num(Origin::Entry(reg)),
                    1 => {}
                    _ => {
                        now[r] = self.new_num(Origin::Phi { block: b, phi: self.phis[b].len() });
                        self.phis[b].push(Phi { reg, num: now[r], args: vec![] });
                    }
                }
            }
            for i in 0..self.lines[b].len() {
                self.lines[b][i].reads.iter_mut().for_each(|r| r.1 = now[r.0.0 as usize]);
                for k in 0..self.lines[b][i].writes.len() {
                    let num = if self.lines[b][i].copies {
                        self.lines[b][i].reads[k].1
                    } else {
                        self.new_num(Origin::Line { block: b, line: i })
                    };
                    let w = &mut self.lines[b][i].writes[k];
                    w.1 = num;
                    now[w.0.0 as usize] = num;
                }
            }
            out[b] = now;
        }
        self.drop_plain_phis(&out);
    }

    fn new_num(&mut self, origin: Origin) -> Num {
        self.origin.push(origin);
        Num(self.origin.len() as u32 - 1)
    }

    /// Per block the registers somebody reads later without a write between.
    fn live(&self, regs: usize) -> Vec<Vec<u64>> {
        let words = regs.div_ceil(64);
        let n = self.lines.len();
        let (mut uses, mut sets) = (vec![vec![0u64; words]; n], vec![vec![0u64; words]; n]);
        for &b in &self.order {
            for l in &self.lines[b] {
                for r in &l.reads {
                    let (w, m) = (r.0.0 as usize / 64, 1 << (r.0.0 % 64));
                    uses[b][w] |= m & !sets[b][w];
                }
                l.writes.iter().for_each(|r| sets[b][r.0.0 as usize / 64] |= 1 << (r.0.0 % 64));
            }
        }
        let mut live = vec![vec![0u64; words]; n];
        let mut changed = true;
        while changed {
            changed = false;
            for &b in self.order.iter().rev() {
                for w in 0..words {
                    let out = self.after[b].iter().fold(0, |o, &s| o | live[s][w]);
                    let new = uses[b][w] | out & !sets[b][w];
                    changed |= new != live[b][w];
                    live[b][w] = new;
                }
            }
        }
        live
    }

    /// A join of one value and itself is that value. Most are: the others alone
    /// get a list of what the ways bring, from what each register holds at the
    /// end of each block.
    fn drop_plain_phis(&mut self, out: &[Vec<Num>]) {
        fn root(same: &mut [Num], mut v: Num) -> Num {
            while v != NEVER && same[v.0 as usize] != v {
                same[v.0 as usize] = same[same[v.0 as usize].0 as usize];
                v = same[v.0 as usize];
            }
            v
        }
        let mut same: Vec<Num> = (0..self.origin.len() as u32).map(Num).collect();
        let mut changed = true;
        while changed {
            changed = false;
            for (phis, before) in self.phis.iter_mut().zip(&self.before) {
                phis.retain(|phi| {
                    let args = before.iter().map(|&p| out[p][phi.reg.0 as usize]);
                    let mut others = args.map(|a| root(&mut same, a)).filter(|&a| a != phi.num);
                    let Some(v) = others.next().filter(|&v| v != NEVER && others.all(|a| a == v)) else { return true };
                    same[phi.num.0 as usize] = v;
                    changed = true;
                    false
                });
            }
        }
        for (b, phis) in self.phis.iter_mut().enumerate() {
            for (k, phi) in phis.iter_mut().enumerate() {
                self.origin[phi.num.0 as usize] = Origin::Phi { block: b, phi: k };
                phi.args = self.before[b].iter().map(|&p| root(&mut same, out[p][phi.reg.0 as usize])).collect();
            }
        }
        self.lines.iter_mut().flatten().flat_map(|l| l.reads.iter_mut().chain(&mut l.writes)).for_each(|r| r.1 = root(&mut same, r.1));
    }
}

/// Blocks in reverse postorder. The first target of a block comes last, so the
/// text follows the way that is not taken.
pub fn order(after: &[Vec<usize>]) -> Vec<usize> {
    let mut seen = vec![false; after.len()];
    let (mut post, mut stack) = (Vec::new(), vec![(0, 0)]);
    seen[0] = true;
    while let Some(top) = stack.last_mut() {
        let (b, k) = *top;
        top.1 += 1;
        match after[b].get(k) {
            Some(&s) if !seen[s] => {
                seen[s] = true;
                stack.push((s, 0));
            }
            Some(_) => {}
            None => {
                post.push(b);
                stack.pop();
            }
        }
    }
    post.reverse();
    post
}

/// The loops, and the innermost one of each block.
fn loops(
    order: &[usize],
    rank: &[usize],
    above: &[usize],
    before: &[Vec<usize>],
) -> Result<(Vec<Loop>, Vec<Option<usize>>), Refused> {
    let mut all: Vec<Loop> = Vec::new();
    let mut inner = vec![None; before.len()];
    for &h in order {
        let back: Vec<usize> = before[h].iter().copied().filter(|&p| rank[p] >= rank[h]).collect();
        if back.iter().any(|&p| !dominates(above, h, p)) {
            return Err(Refused::not_yet(0, "a loop with two ways in"));
        }
        if back.is_empty() {
            continue;
        }
        let mut has = vec![false; before.len()];
        has[h] = true;
        let mut stack = back;
        while let Some(b) = stack.pop() {
            if !std::mem::replace(&mut has[b], true) {
                stack.extend(&before[b]);
            }
        }
        // Headers come in order, so an outer loop is always found first.
        let outer = inner[h];
        (0..has.len()).filter(|&b| has[b]).for_each(|b| inner[b] = Some(all.len()));
        all.push(Loop { header: h, has, outer });
    }
    Ok((all, inner))
}

/// The same order with the blocks of a loop side by side.
fn whole_loops(
    order: &[usize],
    before: &[Vec<usize>],
    above: &[usize],
    loops: &[Loop],
    inner: &[Option<usize>],
) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::with_capacity(order.len());
    let mut done = vec![false; before.len()];
    let mut open: Vec<usize> = Vec::new();
    while out.len() < order.len() {
        while open.last().is_some_and(|&l| (0..done.len()).all(|b| done[b] || !loops[l].has[b])) {
            open.pop();
        }
        let ready = |&&b: &&usize| {
            let inside = open.last().is_none_or(|&l| loops[l].has[b]);
            !done[b] && inside && before[b].iter().all(|&p| done[p] || dominates(above, b, p))
        };
        let Some(&b) = order.iter().find(ready) else { break };
        if let Some(l) = inner[b].filter(|&l| loops[l].header == b) {
            open.push(l);
        }
        done[b] = true;
        out.push(b);
    }
    out
}

pub fn dominates(above: &[usize], a: usize, mut b: usize) -> bool {
    while b != a {
        if above[b] == b {
            return false;
        }
        b = above[b];
    }
    true
}

/// Per block the last one that every way to it passes; itself for the first.
pub fn dominators(order: &[usize], rank: &[usize], before: &[Vec<usize>]) -> Vec<usize> {
    let mut above = vec![usize::MAX; before.len()];
    above[order[0]] = order[0];
    let mut changed = true;
    while changed {
        changed = false;
        for &b in &order[1..] {
            let mut new = usize::MAX;
            for &p in before[b].iter().filter(|&&p| above[p] != usize::MAX) {
                let mut a = p;
                if new == usize::MAX {
                    new = a;
                }
                while a != new {
                    while rank[a] > rank[new] {
                        a = above[a];
                    }
                    while rank[new] > rank[a] {
                        new = above[new];
                    }
                }
            }
            changed |= above[b] != new;
            above[b] = new;
        }
    }
    above
}
