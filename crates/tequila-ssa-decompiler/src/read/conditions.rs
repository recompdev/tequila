//! True or false per lane, as ordered decision diagrams: equal conditions have
//! equal numbers, so what a lane does can be proved by comparing them.

use crate::hash::Map as HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cond(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Node {
    atom: u32,
    no: Cond,
    yes: Cond,
}

/// The conditions of one program over numbered atoms. A lower atom number is
/// asked first.
#[derive(Debug, Clone)]
pub struct Conds {
    nodes: Vec<Node>,
    known: HashMap<Node, Cond>,
    chosen: HashMap<(Cond, Cond, Cond), Cond>,
    most: usize,
}

const LEAF: u32 = u32::MAX;
/// Larger conditions are refused.
const MOST: usize = 1 << 18;

impl Default for Conds {
    fn default() -> Self {
        let leaf = |c| Node { atom: LEAF, no: c, yes: c };
        Conds { nodes: vec![leaf(Cond::NEVER), leaf(Cond::ALWAYS)], known: HashMap::default(), chosen: HashMap::default(), most: MOST }
    }
}

impl Cond {
    pub const NEVER: Cond = Cond(0);
    pub const ALWAYS: Cond = Cond(1);
}

impl Conds {
    /// Whether `c` is made of more parts than `most`.
    pub fn larger(&self, c: Cond, most: usize) -> bool {
        let (mut seen, mut stack) = (crate::hash::Set::default(), vec![c]);
        while let Some(c) = stack.pop() {
            if let Some((_, no, yes)) = self.split(c)
                && seen.insert(c)
            {
                stack.extend([no, yes]);
            }
            if seen.len() > most {
                return true;
            }
        }
        false
    }

    pub fn too_large(&self) -> bool {
        self.nodes.len() > self.most
    }

    /// Room for questions of another kind, that must not end for want of it.
    pub fn more_room(&mut self) {
        self.most = self.nodes.len() + MOST;
    }

    /// So many that a new start is better before going on.
    pub fn crowded(&self) -> bool {
        self.nodes.len() > MOST / 4
    }

    /// The new start: no condition is known any more. The tables keep their
    /// room, which the next ones fill again.
    pub fn clear(&mut self) {
        self.nodes.truncate(2);
        self.known.clear();
        self.chosen.clear();
        self.most = MOST;
    }

    pub fn atom(&mut self, atom: u32) -> Cond {
        self.node(atom, Cond::NEVER, Cond::ALWAYS)
    }

    fn node(&mut self, atom: u32, no: Cond, yes: Cond) -> Cond {
        if no == yes {
            return no;
        }
        let n = Node { atom, no, yes };
        *self.known.entry(n).or_insert_with(|| {
            self.nodes.push(n);
            Cond(self.nodes.len() as u32 - 1)
        })
    }

    /// The first atom asked, and what remains when it does not hold and when
    /// it does.
    pub fn split(&self, c: Cond) -> Option<(u32, Cond, Cond)> {
        let n = self.nodes[c.0 as usize];
        (n.atom != LEAF).then_some((n.atom, n.no, n.yes))
    }

    fn at(&self, c: Cond, atom: u32) -> (Cond, Cond) {
        let n = self.nodes[c.0 as usize];
        if n.atom == atom { (n.no, n.yes) } else { (c, c) }
    }

    /// `c ? yes : no`.
    pub fn choose(&mut self, c: Cond, yes: Cond, no: Cond) -> Cond {
        match (c, yes, no) {
            (Cond::ALWAYS, ..) => return yes,
            (Cond::NEVER, ..) => return no,
            (_, Cond::ALWAYS, Cond::NEVER) => return c,
            _ if yes == no => return yes,
            _ if self.too_large() => return Cond::NEVER,
            _ => {}
        }
        if let Some(&r) = self.chosen.get(&(c, yes, no)) {
            return r;
        }
        let atom = [c, yes, no].iter().map(|x| self.nodes[x.0 as usize].atom).min().unwrap_or(LEAF);
        let ((c0, c1), (y0, y1), (n0, n1)) = (self.at(c, atom), self.at(yes, atom), self.at(no, atom));
        let (lo, hi) = (self.choose(c0, y0, n0), self.choose(c1, y1, n1));
        let r = self.node(atom, lo, hi);
        self.chosen.insert((c, yes, no), r);
        r
    }

    pub fn and(&mut self, a: Cond, b: Cond) -> Cond {
        self.choose(a, b, Cond::NEVER)
    }

    pub fn or(&mut self, a: Cond, b: Cond) -> Cond {
        self.choose(a, Cond::ALWAYS, b)
    }

    pub fn not(&mut self, a: Cond) -> Cond {
        self.choose(a, Cond::NEVER, Cond::ALWAYS)
    }

    pub fn xor(&mut self, a: Cond, b: Cond) -> Cond {
        let n = self.not(b);
        self.choose(a, n, b)
    }

    pub fn implies(&mut self, a: Cond, b: Cond) -> bool {
        let n = self.not(b);
        self.and(a, n) == Cond::NEVER
    }

    /// A form of `c` that is right wherever `known` holds, and asks no more.
    pub fn given(&mut self, c: Cond, known: Cond) -> Cond {
        let (Some((atom, k0, k1)), Some((own, ..))) = (self.split(known), self.split(c)) else { return c };
        if own < atom {
            let (c0, c1) = self.at(c, own);
            let (lo, hi) = (self.given(c0, known), self.given(c1, known));
            return self.node(own, lo, hi);
        }
        if own > atom {
            let either = self.from_atom(known, own);
            return self.given(c, either);
        }
        let (c0, c1) = self.at(c, atom);
        if k0 == Cond::NEVER {
            return self.given(c1, k1);
        }
        if k1 == Cond::NEVER {
            return self.given(c0, k0);
        }
        let (lo, hi) = (self.given(c0, k0), self.given(c1, k1));
        self.node(atom, lo, hi)
    }

    /// What `c` says of the atoms from `first` on, whatever the ones before it
    /// answer. Taken at once: one atom after the other makes the whole of `c`
    /// anew for each.
    fn from_atom(&mut self, c: Cond, first: u32) -> Cond {
        let (mut seen, mut stack, mut rest) = (crate::hash::Set::default(), vec![c], vec![]);
        while let Some(c) = stack.pop() {
            if !seen.insert(c) {
                continue;
            }
            match self.split(c) {
                Some((atom, no, yes)) if atom < first => stack.extend([yes, no]),
                _ if c == Cond::ALWAYS => return c,
                _ => rest.push(c),
            }
        }
        rest.into_iter().fold(Cond::NEVER, |all, c| self.or(all, c))
    }

    /// `c` with one atom's answer put in.
    pub fn with(&mut self, c: Cond, atom: u32, answer: bool) -> Cond {
        let mut known = self.atom(atom);
        if !answer {
            known = self.not(known);
        }
        self.given(c, known)
    }

    /// `c` with each atom that `to` names answered by another condition.
    pub fn replace(&mut self, c: Cond, to: &HashMap<u32, Cond>) -> Cond {
        fn go(all: &mut Conds, c: Cond, to: &HashMap<u32, Cond>, done: &mut HashMap<Cond, Cond>) -> Cond {
            let Some((atom, no, yes)) = all.split(c) else { return c };
            if let Some(&r) = done.get(&c) {
                return r;
            }
            let (no, yes) = (go(all, no, to, done), go(all, yes, to, done));
            let own = to.get(&atom).copied().unwrap_or_else(|| all.atom(atom));
            let r = all.choose(own, yes, no);
            done.insert(c, r);
            r
        }
        go(self, c, to, &mut HashMap::default())
    }

    /// The atoms `c` asks, in order.
    pub fn atoms(&self, c: Cond) -> Vec<u32> {
        let (mut seen, mut stack, mut out) = (crate::hash::Set::default(), vec![c], vec![]);
        while let Some(c) = stack.pop() {
            if let Some((atom, no, yes)) = self.split(c)
                && seen.insert(c)
            {
                out.push(atom);
                stack.extend([no, yes]);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_conditions_are_one_number() {
        let mut c = Conds::default();
        let (a, b) = (c.atom(0), c.atom(1));
        let ab = c.and(a, b);
        let not = c.not(ab);
        let (na, nb) = (c.not(a), c.not(b));
        assert_eq!(not, c.or(na, nb));
        assert!(c.implies(ab, a));
        assert_eq!(c.given(ab, a), b);
        assert_eq!(c.with(ab, 0, false), Cond::NEVER);
        assert_eq!(c.atoms(ab), [0, 1]);
    }

    /// `known` says something of the atoms that are asked only through the ones
    /// before them.
    #[test]
    fn what_a_long_condition_says_of_its_last_atoms() {
        let mut c = Conds::default();
        let [a, b, d] = [0, 1, 2].map(|n| c.atom(n));
        let known = c.choose(a, d, b);
        assert_eq!(c.given(d, known), d);
        let not = c.not(b);
        let (one, two) = (c.and(b, d), c.and(not, d));
        let known = c.choose(a, one, two);
        assert_eq!(c.given(d, known), Cond::ALWAYS);
    }

    /// After `clear` the same questions get the numbers a new table gives them.
    #[test]
    fn a_cleared_table_numbers_as_a_new_one() {
        let ask = |c: &mut Conds| {
            let [a, b, d] = [4, 1, 2].map(|n| c.atom(n));
            let both = c.and(a, b);
            [a, b, d, both, c.choose(d, both, a), c.not(both)]
        };
        let mut used = Conds::default();
        let (x, y) = (used.atom(7), used.atom(3));
        used.or(x, y);
        used.clear();
        assert_eq!(ask(&mut used), ask(&mut Conds::default()));
        assert!(!used.crowded());
    }
}
