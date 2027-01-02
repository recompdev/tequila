//! What one turn of a loop leaves in a join, as a tree of choices. Registers
//! that take a hit together have equal trees, whatever they hold.

use crate::hash::Map as HashMap;

use super::view::View;
use crate::clean::{Join, Op, Value};

/// A choice of what comes out, down to its leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Tree {
    /// What the join held before the turn.
    Old,
    /// Something else.
    New(Value),
    /// A select, by the key of its condition.
    Choice(u32, Box<Tree>, Box<Tree>),
    /// The ways into a node, each from its last node.
    Ways(usize, Vec<(usize, Tree)>),
}

impl Tree {
    pub fn choice(when: u32, yes: Tree, no: Tree) -> Tree {
        if yes == no { yes } else { Tree::Choice(when, yes.into(), no.into()) }
    }

    pub fn ways(node: usize, ways: Vec<(usize, Tree)>) -> Tree {
        match ways.first() {
            Some(first) if ways.iter().all(|w| w.1 == first.1) => first.1.clone(),
            _ => Tree::Ways(node, ways),
        }
    }

    /// The same choices with other leaves.
    pub fn map(&self, leaf: &impl Fn(Option<Value>) -> Tree) -> Tree {
        match self {
            Tree::Old => leaf(None),
            Tree::New(v) => leaf(Some(*v)),
            Tree::Choice(c, yes, no) => Tree::choice(*c, yes.map(leaf), no.map(leaf)),
            Tree::Ways(n, ways) => Tree::ways(*n, ways.iter().map(|(p, t)| (*p, t.map(leaf))).collect()),
        }
    }

    pub fn leaves(&self, out: &mut Vec<Option<Value>>) {
        match self {
            Tree::Old => out.push(None),
            Tree::New(v) => out.push(Some(*v)),
            Tree::Choice(_, yes, no) => {
                yes.leaves(out);
                no.leaves(out);
            }
            Tree::Ways(_, ways) => ways.iter().for_each(|w| w.1.leaves(out)),
        }
    }

    /// The part where something is decided: ways that leave all as it was lie
    /// round it.
    pub fn heart(&self) -> &Tree {
        if let Tree::Ways(_, ways) = self {
            let mut other = ways.iter().filter(|w| w.1 != Tree::Old);
            if let Some((_, t @ (Tree::Ways(..) | Tree::Choice(..)))) = other.next()
                && other.all(|w| w.1 == *t)
            {
                return t.heart();
            }
        }
        self
    }

    /// The ways into node `n`, where nothing changes but there.
    pub fn only_at(&self, n: usize) -> Option<&Vec<(usize, Tree)>> {
        fn find<'t>(t: &'t Tree, n: usize, found: &mut Option<&'t Vec<(usize, Tree)>>) -> bool {
            match t {
                Tree::Old => true,
                Tree::New(_) => false,
                Tree::Ways(at, ways) if *at == n => {
                    *found = Some(ways);
                    true
                }
                Tree::Ways(_, ways) => ways.iter().all(|w| find(&w.1, n, found)),
                Tree::Choice(_, a, b) => find(a, n, found) && find(b, n, found),
            }
        }
        let mut found = None;
        find(self, n, &mut found).then_some(found).flatten()
    }

    /// The part that decides at the same place as `like`.
    pub fn part(&self, like: &Tree) -> Option<&Tree> {
        let same = match (self, like) {
            (Tree::Ways(a, _), Tree::Ways(b, _)) => a == b,
            (Tree::Choice(a, ..), Tree::Choice(b, ..)) => a == b,
            _ => false,
        };
        if same {
            return Some(self);
        }
        match self {
            Tree::Choice(_, yes, no) => yes.part(like).or_else(|| no.part(like)),
            Tree::Ways(_, ways) => ways.iter().find_map(|w| w.1.part(like)),
            _ => None,
        }
    }
}

/// Makes the trees of one loop, with `has` its nodes.
pub(super) struct Trees<'a> {
    pub v: &'a View<'a>,
    pub header: usize,
    pub has: &'a [bool],
    made: HashMap<Value, Tree>,
}

impl<'a> Trees<'a> {
    pub fn new(v: &'a View<'a>, header: usize, has: &'a [bool]) -> Self {
        Trees { v, header, has, made: HashMap::default() }
    }

    /// What a turn leaves in `j`, a join of the loop's header.
    pub fn turn(&mut self, j: Join) -> Tree {
        self.made.clear();
        let back: Vec<(usize, Value)> =
            self.v.sets[&j].iter().filter(|s| self.has[s.0]).map(|s| (s.0, s.2)).collect();
        let ways = back.into_iter().map(|(p, x)| (p, self.tree(x, Some(j)))).collect();
        Tree::ways(self.header, ways)
    }

    /// What `x` may be, `old` the join that counts as unchanged.
    pub fn tree(&mut self, x: Value, old: Option<Join>) -> Tree {
        let v = self.v;
        let x = v.plain(x);
        if let Some(t) = self.made.get(&x) {
            return t.clone();
        }
        let t = match v.op(x) {
            Op::Join(j) if Some(j) == old => Tree::Old,
            Op::Join(j) if self.inside(j) => {
                let ways = v.sets[&j].iter().map(|s| (s.0, s.2)).collect::<Vec<_>>();
                let ways = ways.into_iter().map(|(p, x)| (p, self.tree(x, old))).collect();
                Tree::ways(v.at[&j], ways)
            }
            Op::Select => {
                let &[when, yes, no] = v.args(x) else { return Tree::New(x) };
                Tree::choice(v.key(when), self.tree(yes, old), self.tree(no, old))
            }
            _ => Tree::New(Value(v.key(x))),
        };
        // What does not hang on the old number is one thing, however it is made.
        let t = match &t {
            Tree::Choice(..) | Tree::Ways(..) if old.is_some() => {
                let mut leaves = vec![];
                t.leaves(&mut leaves);
                if leaves.contains(&None) { t } else { Tree::New(x) }
            }
            _ => t,
        };
        self.made.insert(x, t.clone());
        t
    }

    /// Joins of the loop's own flow: those of its header and of loops in it
    /// are leaves.
    fn inside(&self, j: Join) -> bool {
        let Some(&n) = self.v.at.get(&j) else { return false };
        let g = &self.v.d.graph;
        let heads = g.inner[n].is_some_and(|l| g.loops[l].header == n);
        self.has[n] && !heads && self.v.sets.contains_key(&j)
    }
}
