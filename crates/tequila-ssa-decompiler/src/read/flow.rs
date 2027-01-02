//! Pass 5: the program of one lane. Lines that run for some lanes only go into
//! a node of their own, a jump whose end a lane already knows goes there at
//! once, and the registers are numbered again: a lane that skipped a write
//! keeps what it had.

use crate::hash::{Map as HashMap, Set as HashSet};

use super::Refused;
use super::blocks::Block;
use super::conditions::Cond;
use super::lanes::{Atom, Counts, Lanes, Over, Uses, Way};
use super::registers::Reg;
use super::values::{Graph, Line, NEVER, Num, Origin, Phi};

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A console instruction.
    Line { block: usize, line: usize, uses: Uses },
    /// Stores a condition for later.
    Keep { atom: u32, cond: Cond },
    /// Asks whether some lane has it.
    Any { atom: u32, cond: Cond },
    /// Counts the lanes that have it.
    Count { atom: u32, cond: Cond, how: Counts },
}

#[derive(Debug, Clone)]
pub struct Node {
    pub items: Vec<Item>,
    pub exit: Way,
    /// What a lane knows here.
    known: Cond,
}

pub struct Flow {
    pub nodes: Vec<Node>,
    /// One line per item, then one that reads what the exit asks.
    pub graph: Graph,
}

struct Builder<'a, 'b> {
    blocks: &'a [Block],
    lanes: &'a mut Lanes<'b>,
    nodes: Vec<Node>,
    /// The node a loop begins with, and the loop.
    starts: HashMap<usize, usize>,
    /// The block of each node, `None` for one between two.
    of: Vec<Option<usize>>,
    /// The atoms that ask all lanes at a line, by block and line, in their
    /// order; and how many atoms are in it.
    asked: HashMap<(usize, usize), Vec<u32>>,
    listed: usize,
}

pub fn flow(blocks: &[Block], g: &Graph, lanes: &mut Lanes) -> Result<Flow, Refused> {
    lanes.find_counted();
    let mut f = Builder { blocks, lanes, nodes: vec![], starts: HashMap::default(), of: vec![], asked: HashMap::default(), listed: 0 };
    let mut first = vec![usize::MAX; blocks.len()];
    let mut last = vec![usize::MAX; blocks.len()];
    for &b in &g.order {
        first[b] = f.node(f.lanes.reach[b]);
        last[b] = f.block(b, first[b]);
        f.of.resize(f.nodes.len(), Some(b));
    }
    // What is kept on each way from one block to another, in the order of the keeps.
    let mut kept: HashMap<(usize, usize), Vec<Item>> = HashMap::default();
    for k in &f.lanes.keeps {
        kept.entry((k.from, k.to)).or_default().push(Item::Keep { atom: k.atom, cond: k.cond });
    }
    for &b in &g.order {
        let way = f.lanes.way_out(b);
        let mut to = |t: usize| {
            let Some(items) = kept.get(&(b, t)).cloned() else { return first[t] };
            f.nodes.push(Node { items, exit: Way::All(first[t]), known: Cond::ALWAYS });
            f.nodes.len() - 1
        };
        f.nodes[last[b]].exit = match way {
            Way::All(t) => Way::All(to(t)),
            Way::Split { when, yes, no } => Way::Split { when, yes: to(yes), no: to(no) },
            Way::End => Way::End,
        };
    }
    f.of.resize(f.nodes.len(), None);
    f.drop_unused_keeps();
    let whole = f.nodes.clone();
    f.thread();
    // Past its size an answer is `never`, which is no answer.
    if f.lanes.conds.too_large() {
        return Err(Refused::not_yet(0, "masks that depend on each other in too many ways"));
    }
    let mut made = f.graph();
    if made.is_err() {
        // A way past the start of a loop is a second way in.
        f.starts = g.loops.iter().enumerate().map(|(l, x)| (first[x.header], l)).collect();
        f.nodes = whole;
        f.thread();
        made = f.graph();
    }
    let (nodes, mut graph) = made?;
    f.nodes = nodes;
    f.lanes.conds.more_room();
    f.forget_old(&mut graph);
    Ok(Flow { nodes: f.nodes, graph })
}

pub fn targets(way: Way) -> Vec<usize> {
    match way {
        Way::All(t) => vec![t],
        // The way that is not taken first: it is the text's next line.
        Way::Split { yes, no, .. } => vec![yes, no],
        Way::End => vec![],
    }
}

impl Builder<'_, '_> {
    fn graph(&mut self) -> Result<(Vec<Node>, Graph), Refused> {
        let (nodes, lines) = self.finish();
        let after = nodes.iter().map(|n| targets(n.exit)).collect();
        Ok((nodes, Graph::new(lines, after)?))
    }

    fn node(&mut self, known: Cond) -> usize {
        self.nodes.push(Node { items: vec![], exit: Way::End, known });
        self.nodes.len() - 1
    }

    /// Puts a block's lines in nodes from `at` on; the node that ends it.
    fn block(&mut self, b: usize, at: usize) -> usize {
        let mut list = Vec::new();
        for i in 0..self.blocks[b].insts.len() {
            if !self.lanes.only_masks(b, i) {
                let run = self.lanes.runs[b][i];
                let guard = self.lanes.short(b, run);
                list.push((guard, Item::Line { block: b, line: i, uses: self.lanes.uses(b, i) }));
            }
            // The line above may have asked for one more.
            for n in self.listed..self.lanes.atoms.len() {
                if let Atom::Any { block, line, .. } | Atom::Counted { block, line, .. } = self.lanes.atoms[n] {
                    self.asked.entry((block, line)).or_default().push(n as u32);
                }
            }
            self.listed = self.lanes.atoms.len();
            let any = |&n: &u32| match self.lanes.atoms[n as usize] {
                Atom::Any { mask, .. } => (Cond::ALWAYS, Item::Any { atom: n, cond: mask }),
                Atom::Counted { mask, how, .. } => (Cond::ALWAYS, Item::Count { atom: n, cond: mask, how }),
                _ => unreachable!("only these are listed"),
            };
            list.extend(self.asked.get(&(b, i)).into_iter().flatten().map(any));
        }
        self.nest(list, at)
    }

    /// Lines in a row that some lanes skip become a node those lanes go round.
    fn nest(&mut self, mut list: Vec<(Cond, Item)>, mut at: usize) -> usize {
        while !list.is_empty() {
            let known = self.nodes[at].known;
            if self.lanes.conds.and(list[0].0, known) == Cond::NEVER {
                // No lane comes here with what the line asks.
                list.remove(0);
                continue;
            }
            let guard = self.lanes.conds.given(list[0].0, known);
            if guard == Cond::ALWAYS {
                let item = list.remove(0).1;
                self.nodes[at].items.push(item);
                continue;
            }
            let (mut inside, mut rest) = (vec![], vec![]);
            let mut taken = 0;
            for (k, (g, item)) in list.iter().enumerate() {
                let both = self.lanes.conds.and(*g, known);
                if self.lanes.conds.implies(both, guard) {
                    // Lines for all lanes since the last one of these go first.
                    self.nodes[at].items.append(&mut rest);
                    inside.push((*g, item.clone()));
                    taken = k + 1;
                } else if *g == Cond::ALWAYS && self.may_pass(item, inside.iter().map(|x| &x.1)) {
                    rest.push(item.clone());
                } else {
                    break;
                }
            }
            list.drain(..taken);
            let within = self.lanes.conds.and(known, guard);
            let first = self.node(within);
            let last = self.nest(inside, first);
            let next = self.node(known);
            self.nodes[at].exit = Way::Split { when: guard, yes: first, no: next };
            self.nodes[last].exit = Way::All(next);
            at = next;
        }
        at
    }

    /// Whether a line may be done before the others: no register in common, and
    /// no memory it could see changed.
    fn may_pass<'x>(&self, item: &Item, mut others: impl Iterator<Item = &'x Item>) -> bool {
        let touched = |x: &Item| match x {
            Item::Line { block, line, .. } => Some(&self.blocks[*block].insts[*line]),
            _ => None,
        };
        let Some(own) = touched(item) else { return false };
        // A mask is made of answers: no register says that it waits for them.
        let asked = match item {
            Item::Line { uses, .. } => self.atoms_of(uses.conds.iter().flatten().copied().chain(uses.masks.iter().map(|m| m.cond))),
            _ => vec![],
        };
        let answers = |x: &Item| match *x {
            Item::Line { block, line, .. } => asked.iter().any(|&a| self.lanes.atoms[a as usize] == Atom::Line { block, line }),
            _ => false,
        };
        !own.is_vector()
            && !matches!(own.name(), "s_barrier" | "s_waitcnt_vscnt")
            && others.all(|o| {
                if answers(o) {
                    return false;
                }
                let Some(o) = touched(o) else { return false };
                let (a, b) = (&own.touched, &o.touched);
                let apart = |x: &[Reg], y: &[Reg]| !x.iter().any(|r| y.contains(r));
                let stores = o.name().contains("_store") || o.name().contains("_atomic");
                let clash = stores && own.name().contains("_load");
                apart(&a.writes, &b.writes) && apart(&a.writes, &b.reads) && apart(&a.reads, &b.writes) && !clash
            })
    }

    fn atoms_of(&self, conds: impl Iterator<Item = Cond>) -> Vec<u32> {
        conds.flat_map(|c| self.lanes.conds.atoms(c)).collect()
    }

    /// The conditions nobody asks for later need not be stored.
    fn drop_unused_keeps(&mut self) {
        let mut used: HashSet<u32> = HashSet::default();
        let mut open: Vec<u32> = Vec::new();
        for n in &self.nodes {
            let lines = n.items.iter().flat_map(|i| match i {
                Item::Line { uses, .. } => uses.conds.iter().flatten().copied().chain(uses.masks.iter().map(|m| m.cond)).collect(),
                Item::Any { cond, .. } | Item::Count { cond, .. } => vec![*cond],
                Item::Keep { .. } => vec![],
            });
            let exit = match n.exit {
                Way::Split { when, .. } => Some(when),
                _ => None,
            };
            open.extend(self.atoms_of(lines.chain(exit)));
        }
        // What is stored for each atom, in the order of the nodes.
        let mut stored: HashMap<u32, Vec<Cond>> = HashMap::default();
        for i in self.nodes.iter().flat_map(|n| &n.items) {
            if let Item::Keep { atom, cond } = i {
                stored.entry(*atom).or_default().push(*cond);
            }
        }
        while let Some(a) = open.pop() {
            if used.insert(a) {
                open.extend(self.atoms_of(stored.get(&a).into_iter().flatten().copied()));
            }
        }
        for n in &mut self.nodes {
            n.items.retain(|i| !matches!(i, Item::Keep { atom, .. } if !used.contains(atom)));
        }
    }

    /// Sends each way through empty nodes to where it ends up.
    fn thread(&mut self) {
        let mut into = vec![0; self.nodes.len()];
        for n in &self.nodes {
            targets(n.exit).into_iter().for_each(|t| into[t] += 1);
        }
        for n in 0..self.nodes.len() {
            let known = self.nodes[n].known;
            let exit = match self.nodes[n].exit {
                Way::All(t) | Way::Split { when: Cond::ALWAYS, yes: t, .. } | Way::Split { when: Cond::NEVER, no: t, .. } => {
                    Way::All(self.end_of(t, known, 0))
                }
                Way::Split { when, yes, no } => {
                    let with = self.lanes.conds.and(known, when);
                    let not = self.lanes.conds.not(when);
                    let without = self.lanes.conds.and(known, not);
                    let (yes, no) = (self.end_of(yes, with, 0), self.end_of(no, without, 0));
                    if yes == no { Way::All(yes) } else { Way::Split { when, yes, no } }
                }
                Way::End => Way::End,
            };
            self.nodes[n].exit = exit;
        }
    }

    fn end_of(&mut self, t: usize, known: Cond, deep: usize) -> usize {
        let end = self.past(t, known, deep);
        // Not into a loop but by its start.
        let inside = |&l: &usize| end != t && self.of[end].is_none_or(|b| self.lanes.in_loop(l, b));
        if self.starts.get(&t).is_some_and(inside) { t } else { end }
    }

    fn past(&mut self, t: usize, known: Cond, deep: usize) -> usize {
        if !self.nodes[t].items.is_empty() || deep > self.nodes.len() {
            return t;
        }
        match self.nodes[t].exit {
            Way::All(next) => self.end_of(next, known, deep + 1),
            Way::Split { when, yes, no } => {
                // What the way knows and the node does not contradict.
                let both = self.lanes.conds.and(known, self.nodes[t].known);
                if both == Cond::NEVER || known == Cond::ALWAYS {
                    return t;
                }
                match self.lanes.conds.given(when, both) {
                    Cond::ALWAYS => self.end_of(yes, both, deep + 1),
                    Cond::NEVER => self.end_of(no, both, deep + 1),
                    _ => t,
                }
            }
            Way::End => t,
        }
    }

    /// Joins nodes that only follow each other, leaves out those nothing leads
    /// to, and says what each line reads and writes.
    fn finish(&mut self) -> (Vec<Node>, Vec<Vec<Line>>) {
        let mut into = vec![0usize; self.nodes.len()];
        let mut live = vec![false; self.nodes.len()];
        let mut stack = vec![0];
        into[0] = 1;
        while let Some(n) = stack.pop() {
            if !std::mem::replace(&mut live[n], true) {
                for t in targets(self.nodes[n].exit) {
                    into[t] += 1;
                    stack.push(t);
                }
            }
        }
        let mut place = vec![usize::MAX; self.nodes.len()];
        let mut out = Vec::new();
        // The exits are as they were until the nodes are joined.
        let mut follows = vec![false; self.nodes.len()];
        for p in (0..self.nodes.len()).filter(|&p| live[p]) {
            if let Way::All(n) = self.nodes[p].exit {
                follows[n] = true;
            }
        }
        for n in (0..self.nodes.len()).filter(|&n| live[n]) {
            if into[n] == 1 && follows[n] && n != 0 {
                continue;
            }
            // A node goes to one place: it is not looked at again but for its exit.
            let mut node = Node { items: std::mem::take(&mut self.nodes[n].items), ..self.nodes[n] };
            place[n] = out.len();
            while let Way::All(t) = node.exit {
                if into[t] != 1 || t == n {
                    break;
                }
                node.items.append(&mut self.nodes[t].items);
                node.exit = self.nodes[t].exit;
            }
            out.push(node);
        }
        for n in &mut out {
            n.exit = match n.exit {
                Way::All(t) => Way::All(place[t]),
                Way::Split { when, yes, no } => Way::Split { when, yes: place[yes], no: place[no] },
                Way::End => Way::End,
            };
        }
        let lines = out.iter().map(|n| self.lines(n)).collect();
        (out, lines)
    }

    fn lines(&self, n: &Node) -> Vec<Line> {
        let flag = |a: u32| Reg::flag(a as u16);
        let flags = |conds: &[Cond]| -> Vec<Reg> { self.atoms_of(conds.iter().copied()).into_iter().map(flag).collect() };
        let mut lines: Vec<Line> = n
            .items
            .iter()
            .map(|i| match i {
                Item::Line { block, line, uses } => {
                    let conds: Vec<Cond> = uses.conds.iter().flatten().copied().chain(uses.masks.iter().map(|m| m.cond)).collect();
                    let own = Atom::Line { block: *block, line: *line };
                    let answer = self.lanes.number_of(&own).map(flag);
                    let writes = self.blocks[*block].insts[*line].touched.writes.iter().copied();
                    let numbers = writes.filter(|&r| r != Reg::SCC && r != Reg::scalar(126) && r != Reg::scalar(127));
                    let inst = &self.blocks[*block].insts[*line];
                    // Not where the registers hold a mask of lanes.
                    let copies = inst.is_copy() || inst.is_scalar_copy() && uses.regs == inst.touched.reads && answer.is_none();
                    let counted = if let Over::There(atom) = uses.over { Some(flag(atom)) } else { None };
                    let reads = uses.regs.iter().copied().chain(flags(&conds)).chain(counted);
                    Line { copies, ..Line::new(reads, numbers.chain(answer)) }
                }
                Item::Keep { atom, cond } | Item::Any { atom, cond } | Item::Count { atom, cond, .. } => Line::new(flags(&[*cond]), [flag(*atom)]),
            })
            .collect();
        let asked = match n.exit {
            Way::Split { when, .. } => flags(&[when]),
            _ => vec![],
        };
        lines.push(Line::new(asked, []));
        lines
    }

    /// A joined value that no lane reads which came one of the ways: what it
    /// was on that way does not matter.
    fn forget_old(&mut self, g: &mut Graph) {
        // An answer is given before a lane asks for it: on a way that brings
        // none, no lane does.
        let none = |n: Num| matches!(g.origin.get(n.0 as usize), Some(Origin::Entry(r)) if r.is_flag());
        for p in g.phis.iter_mut().flatten() {
            p.args.iter_mut().filter(|a| none(**a)).for_each(|a| *a = NEVER);
        }
        let mut users: Vec<(Num, Option<usize>)> = Vec::with_capacity(2 * g.origin.len());
        for &n in &g.order {
            for r in g.lines[n].iter().flat_map(|l| &l.reads) {
                users.push((r.1, Some(n)));
            }
            for p in &g.phis[n] {
                users.extend(p.args.iter().map(|&a| (a, None)));
            }
        }
        // Those of one number stay in their order.
        users.sort_by_key(|u| u.0);
        for n in g.order.clone() {
            let ways: Vec<usize> = g.before[n].clone();
            for (w, &p) in ways.iter().enumerate() {
                if g.goes_back(p, n) || g.left(p, n).next().is_some() {
                    continue;
                }
                let mut known = self.nodes[p].known;
                if let Way::Split { when, yes, .. } = self.nodes[p].exit {
                    let c = if yes == n { when } else { self.lanes.conds.not(when) };
                    known = self.lanes.conds.and(known, c);
                }
                for k in 0..g.phis[n].len() {
                    let Phi { num, args, .. } = &g.phis[n][k];
                    let mut all = users[users.partition_point(|u| u.0 < *num)..].iter().take_while(|u| u.0 == *num);
                    let unread = all.all(|(_, u)| {
                        u.is_some_and(|u| g.inner[u] == g.inner[n] && self.lanes.conds.and(known, self.nodes[u].known) == Cond::NEVER)
                    });
                    // Past their size the conditions say nothing any more.
                    if self.lanes.conds.too_large() {
                        return;
                    }
                    if unread && args[w] != NEVER {
                        g.phis[n][k].args[w] = NEVER;
                    }
                }
            }
        }
    }
}
