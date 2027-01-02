//! Pass 4: lane masks to conditions. EXEC and every other mask becomes a
//! condition per lane, every branch a decision of each lane. Afterwards nobody
//! asks for a mask again.
//!
//! The wave walks its blocks with some lanes switched off. `reach` says which
//! lanes a program written for one lane would have there; the walk proves that
//! the code that runs, runs for those lanes only. What it cannot know before a
//! loop has been walked is guessed, checked where the loop ends and guessed
//! otherwise when wrong: the walk goes back to the loop's start, not to the
//! program's.

use crate::hash::{Map as HashMap, Set as HashSet};

use super::Refused;
use super::blocks::{Block, Exit};
use super::conditions::{Cond, Conds};
use super::gfx10::{Fields, Operand};
use super::registers::{EXEC, Reg, VCC};
use super::values::{Graph, NEVER, Num, Origin};

#[path = "lanes_joins.rs"]
mod joins;
#[path = "lanes_lines.rs"]
mod lines;

pub use lines::{Counts, Over, Uses, Word};

/// What an atom of a condition is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Atom {
    /// The answer of a compare, or a scalar line's condition bit.
    Line { block: usize, line: usize },
    /// Some lane that runs here has the mask.
    Any { block: usize, line: usize, mask: Cond },
    /// No condition but a number: what is counted of the lanes that have the
    /// mask, asked where they all are.
    Counted { block: usize, line: usize, mask: Cond, how: Counts },
    /// The lane is still in the loop.
    Stays { looped: usize },
    /// A mask carried round a loop: true or false per lane, set where control
    /// enters the header and where the lane leaves.
    Kept { block: usize, phi: usize },
    /// A condition bit of the whole wave carried round a loop: what it is in
    /// this turn. Lanes that have left keep an older one.
    Turn { block: usize, phi: usize },
    /// The lane left the loop for this place, and for none asked before it.
    Left { looped: usize, to: usize },
    /// The wave is in this block, whatever way it came: see [`LONG`].
    Here { block: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mask {
    cond: Cond,
    /// Only made of all zeros and all ones: it may be a number as well.
    weak: bool,
    high: bool,
}

/// Where each lane goes from a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    All(usize),
    Split { when: Cond, yes: usize, no: usize },
    End,
}

/// How the wave decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    All,
    /// The whole wave goes one way: taken where the condition holds.
    Whole(Cond),
    /// Lanes with the bit go to `some`, the others wait at the other side. The
    /// wave goes there with them when no lane at all has the mask.
    Lanes { bit: Cond, mask: Cond, some: usize },
}

/// A condition stored for later on the way from one block to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    pub from: usize,
    pub to: usize,
    pub atom: u32,
    pub cond: Cond,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scc {
    Is(Cond),
    /// Some lane has the mask.
    Any(Cond),
}

/// What was learned by walking and has to be known from the start.
#[derive(Debug, Clone, Default)]
struct Guess {
    /// Loops that lanes leave one by one.
    apart: HashSet<usize>,
    /// Branches that ask whether any lane has the mask, for the whole wave.
    any: HashSet<usize>,
    /// How a mask joined at a loop's start is taken: the next guess to try.
    joined: HashMap<(usize, Reg), Joined>,
}

/// What a mask joined at a loop's start is, from the likeliest guess on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Joined {
    /// The lanes still in the loop.
    Reach,
    /// What it was before the loop.
    Fixed,
    /// The same, without the lanes that have left.
    FixedHere,
    /// Something each lane carries round.
    Kept,
    /// The same, without the lanes that have left.
    KeptHere,
    /// One answer for the wave in each turn.
    Turn,
    /// No mask.
    Number,
}

/// The place in the order to go on from.
type Again = usize;

/// How much there was when the walk came to a block.
#[derive(Debug, Clone, Copy, Default)]
struct Mark {
    atoms: usize,
    keeps: usize,
}

/// Walks that go back, beyond which a program is refused.
const MOST_WALKS: usize = 20_000;

/// A condition of more parts than this is a long way. Behind a place that a
/// thousand ways lead to, how the wave came there says nothing of the lanes when
/// they all came, but every question asked after it makes all of it anew. In a
/// program that finds no room so, the place itself becomes the condition. What
/// could only be proved from the way there is refused then.
const LONG: usize = 64;

pub struct Lanes<'a> {
    g: &'a Graph,
    blocks: &'a [Block],
    /// Registers of a mask: 1 or 2.
    words: u8,
    pub conds: Conds,
    pub atoms: Vec<Atom>,
    known: HashMap<Atom, u32>,
    masks: Vec<Option<Mask>>,
    scc: Vec<Option<Scc>>,
    /// The lanes one-lane control has in a block.
    pub reach: Vec<Cond>,
    /// True in every lane of the wave while the wave is in the block.
    facts: Vec<Cond>,
    /// Per line of a block the lanes that run it.
    pub runs: Vec<Vec<Cond>>,
    /// Scalar registers with a word that each lane has for itself.
    own: HashSet<Num>,
    decided: Vec<Decision>,
    /// Per loop: reach and facts before it.
    entered: Vec<(Cond, Cond)>,
    pub keeps: Vec<Keep>,
    guess: Guess,
    /// Long ways are forgotten where all lanes come by them.
    anew: bool,
    /// Per place in the order.
    marks: Vec<Mark>,
}

pub fn lanes<'a>(g: &'a Graph, blocks: &'a [Block], wave64: bool) -> Result<Lanes<'a>, Refused> {
    let mut l = Lanes::new(g, blocks, 1 + u8::from(wave64));
    match l.settle() {
        Err(_) if l.conds.too_large() => {
            l = Lanes::new(g, blocks, 1 + u8::from(wave64));
            l.anew = true;
            l.settle()?;
        }
        other => other?,
    }
    Ok(l)
}

impl<'a> Lanes<'a> {
    fn new(g: &'a Graph, blocks: &'a [Block], words: u8) -> Self {
        let n = blocks.len();
        let entry = |o: &Origin| match *o {
            Origin::Entry(r) if (EXEC..EXEC + words).any(|e| r == Reg::scalar(e)) => {
                Some(Mask { cond: Cond::ALWAYS, weak: false, high: r != Reg::scalar(EXEC) })
            }
            _ => None,
        };
        Lanes {
            g,
            blocks,
            words,
            conds: Conds::default(),
            atoms: vec![],
            known: HashMap::default(),
            masks: g.origin.iter().map(entry).collect(),
            scc: vec![None; g.origin.len()],
            reach: vec![Cond::NEVER; n],
            facts: vec![Cond::ALWAYS; n],
            runs: vec![vec![]; n],
            own: HashSet::default(),
            decided: vec![Decision::All; n],
            entered: vec![(Cond::NEVER, Cond::ALWAYS); g.loops.len()],
            keeps: vec![],
            guess: Guess::default(),
            anew: false,
            marks: vec![Mark::default(); g.order.len()],
        }
    }

    fn settle(&mut self) -> Result<(), Refused> {
        let mut from = 0;
        for _ in 0..MOST_WALKS {
            match self.walk(from)? {
                None => return Ok(()),
                Some(again) => from = self.back_to(again),
            }
        }
        Err(Refused::not_yet(0, "lane masks that do not settle"))
    }

    /// The number of an atom that was asked for before.
    pub fn number_of(&self, a: &Atom) -> Option<u32> {
        self.known.get(a).copied()
    }

    fn atom(&mut self, a: Atom) -> Cond {
        let n = *self.known.entry(a).or_insert_with(|| {
            self.atoms.push(a);
            self.atoms.len() as u32 - 1
        });
        self.conds.atom(n)
    }

    /// Forgets what was found from place `k` of the order on, and what was
    /// guessed of the loops beyond it.
    fn back_to(&mut self, k: usize) -> usize {
        let g = self.g;
        self.guess.joined.retain(|j, _| g.rank[j.0] <= k);
        // Numbers of conditions nobody holds any more stay behind. When they
        // are many, all is made anew, with the guesses so far.
        let k = if self.conds.crowded() { 0 } else { k };
        let later = |b: usize| g.rank[b] >= k;
        for (n, origin) in g.origin.iter().enumerate() {
            if !matches!(origin, Origin::Entry(_)) && later(g.home(Num(n as u32))) {
                (self.masks[n], self.scc[n]) = (None, None);
            }
        }
        for &b in &g.order[k..] {
            self.runs[b].clear();
            self.decided[b] = Decision::All;
        }
        let mark = self.marks[k];
        for a in self.atoms.drain(mark.atoms..) {
            self.known.remove(&a);
        }
        self.keeps.truncate(mark.keeps);
        if k == 0 {
            self.conds.clear();
        }
        k
    }

    fn walk(&mut self, from: usize) -> Result<Option<Again>, Refused> {
        for k in from..self.g.order.len() {
            let b = self.g.order[k];
            self.marks[k] = Mark { atoms: self.atoms.len(), keeps: self.keeps.len() };
            self.enter(b)?;
            for i in 0..self.blocks[b].insts.len() {
                self.line(b, i)?;
                if self.conds.too_large() {
                    return Err(Refused::not_yet(self.at(b, i), "lane conditions that grow too large"));
                }
                let run = self.runs[b][i];
                if self.blocks[b].insts[i].is_vector() && !self.runs_here(b, run) {
                    let elsewhere = Refused::not_yet(self.at(b, i), "code that runs for lanes that are elsewhere");
                    return self.blame(b).map(Some).ok_or(elsewhere);
                }
            }
            if let Some(again) = self.decide(b)? {
                return Ok(Some(again));
            }
            // The loops that end here, the innermost first.
            for l in (0..self.g.loops.len()).rev() {
                let has = &self.g.loops[l].has;
                let ends = has[b] && self.g.order.get(k + 1).is_none_or(|&next| !has[next]);
                if ends && let Some(again) = self.prove_loop(l)? {
                    return Ok(Some(again));
                }
            }
        }
        Ok(None)
    }

    pub fn in_loop(&self, l: usize, block: usize) -> bool {
        self.g.loops[l].has[block]
    }

    fn at(&self, b: usize, i: usize) -> usize {
        self.blocks[b].insts.get(i).map_or(self.blocks[b].offset, |x| x.offset())
    }

    /// `a` and `b` agree in every lane while `known` holds.
    fn same(&mut self, a: Cond, b: Cond, known: Cond) -> bool {
        let differ = self.conds.xor(a, b);
        self.conds.and(differ, known) == Cond::NEVER
    }

    /// Only lanes that belong in the block run.
    fn runs_here(&mut self, b: usize, run: Cond) -> bool {
        let here = self.conds.and(run, self.facts[b]);
        self.conds.implies(here, self.reach[b])
    }

    /// Takes the last branch that sent lanes away as one of the whole wave: the
    /// nearest that every way to the block passes, else the nearest on some way.
    fn blame(&mut self, b: usize) -> Option<Again> {
        let mut at = b;
        while self.g.above[at] != at {
            at = self.g.above[at];
            if matches!(self.decided[at], Decision::Lanes { .. }) && self.guess.any.insert(at) {
                return Some(self.g.rank[at]);
            }
        }
        let (mut seen, mut stack) = (HashSet::default(), vec![b]);
        while let Some(t) = stack.pop() {
            let ways = self.g.before[t].iter().filter(|&&p| !self.g.goes_back(p, t));
            stack.extend(ways.filter(|&&p| seen.insert(p)));
        }
        let away = |&b: &usize| matches!(self.decided[b], Decision::Lanes { .. }) && !self.guess.any.contains(&b);
        let last = seen.into_iter().filter(away).max_by_key(|&b| self.g.rank[b])?;
        self.guess.any.insert(last);
        Some(self.g.rank[last])
    }

    /// Reach and facts on the way from one block to the next, seen from inside
    /// every loop the way leaves.
    fn way(&mut self, from: usize, to: usize) -> (Cond, Cond) {
        let (reach, facts) = (self.reach[from], self.facts[from]);
        match self.decided[from] {
            Decision::All => (reach, facts),
            Decision::Whole(c) => {
                let taken = matches!(self.blocks[from].exit, Exit::Branch { taken, .. } if taken == to);
                let c = if taken { c } else { self.conds.not(c) };
                (self.conds.and(reach, c), self.conds.and(facts, c))
            }
            Decision::Lanes { bit, some, .. } if some == to => (self.conds.and(reach, bit), facts),
            Decision::Lanes { bit, mask, .. } => {
                let (without, none) = (self.conds.not(bit), self.conds.not(mask));
                (self.conds.and(reach, without), self.conds.and(facts, none))
            }
        }
    }

    /// The same, seen from where the way leads.
    fn way_in(&mut self, from: usize, to: usize) -> Result<(Cond, Cond), Refused> {
        let Some(l) = self.g.left(from, to).last() else { return Ok(self.way(from, to)) };
        let (reach, facts) = self.entered[l];
        let mut way = Cond::ALWAYS;
        for t in self.side_places(l)? {
            let own = self.atom(Atom::Left { looped: l, to: t });
            if t == to {
                way = self.conds.and(way, own);
                break;
            }
            let not = self.conds.not(own);
            way = self.conds.and(way, not);
        }
        let facts = if self.guess.apart.contains(&l) { facts } else { self.conds.and(facts, way) };
        Ok((self.conds.and(reach, way), facts))
    }

    /// Where a loop leads beside its one main place: that is where lanes go
    /// that leave alone.
    fn side_places(&mut self, l: usize) -> Result<Vec<usize>, Refused> {
        let leaves = self.leaves(l);
        let mut places: Vec<usize> = leaves.iter().map(|e| e.1).collect();
        places.sort_unstable();
        places.dedup();
        let alone = |&&(p, t): &&(usize, usize)| matches!(self.decided[p], Decision::Lanes { some, .. } if some != t);
        let mut main: Vec<usize> = leaves.iter().filter(alone).map(|e| e.1).collect();
        main.dedup();
        if main.iter().any(|&t| t != main[0]) {
            let offset = self.at(self.g.loops[l].header, 0);
            return Err(Refused::not_yet(offset, "a loop that lanes leave for two places"));
        }
        let main = main.first().or(places.last()).copied();
        places.retain(|&t| Some(t) != main);
        for &(from, to) in &leaves {
            for &t in &places {
                let own = self.atom(Atom::Left { looped: l, to: t });
                let Some((atom, ..)) = self.conds.split(own) else { continue };
                let cond = if t == to { Cond::ALWAYS } else { Cond::NEVER };
                self.add_keep(Keep { from, to, atom, cond });
            }
        }
        Ok(places)
    }

    /// The ways out of a loop.
    fn leaves(&self, l: usize) -> Vec<(usize, usize)> {
        let has = &self.g.loops[l].has;
        let inside = self.g.order.iter().copied().filter(|&b| has[b]);
        inside.flat_map(|b| self.g.after[b].iter().filter(|&&t| !has[t]).map(move |&t| (b, t))).collect()
    }

    fn header_of(&self, b: usize) -> Option<usize> {
        self.g.inner[b].filter(|&l| self.g.loops[l].header == b)
    }

    fn enter(&mut self, b: usize) -> Result<(), Refused> {
        let g = self.g;
        if b == 0 {
            (self.reach[0], self.facts[0]) = (Cond::ALWAYS, Cond::ALWAYS);
        } else {
            let (mut reach, mut facts) = (Cond::NEVER, Cond::NEVER);
            for &p in g.before[b].iter().filter(|&&p| !g.goes_back(p, b)) {
                let (r, f) = self.way_in(p, b)?;
                reach = self.conds.or(reach, r);
                facts = self.conds.or(facts, f);
            }
            if self.anew && reach == facts && self.conds.larger(reach, LONG) {
                reach = self.atom(Atom::Here { block: b });
                facts = reach;
            }
            if let Some(l) = self.header_of(b) {
                self.entered[l] = (reach, facts);
                if self.guess.apart.contains(&l) {
                    let stays = self.atom(Atom::Stays { looped: l });
                    reach = self.conds.and(reach, stays);
                }
            }
            (self.reach[b], self.facts[b]) = (reach, facts);
        }
        for k in 0..g.phis[b].len() {
            self.join(b, k)?;
        }
        Ok(())
    }

    fn is_exec(&self, r: Reg) -> bool {
        (EXEC..EXEC + self.words).any(|e| r == Reg::scalar(e))
    }

    /// Decides the branch that ends a block. `Some`: walk again.
    fn decide(&mut self, b: usize) -> Result<Option<Again>, Refused> {
        let Exit::Branch { taken, next } = self.blocks[b].exit else { return Ok(None) };
        let i = self.blocks[b].insts.len() - 1;
        let offset = self.at(b, i);
        let unknown = || Refused::not_yet(offset, "a branch on a mask of unknown make");
        let name = self.blocks[b].insts[i].name();
        let register = match name {
            "s_cbranch_scc0" | "s_cbranch_scc1" => {
                let n = self.g.lines[b][i].read(Reg::SCC).filter(|&n| n != NEVER).ok_or_else(unknown)?;
                if let Some(Scc::Any(m)) = self.scc[n.0 as usize]
                    && self.g.home(n) == b
                {
                    return self.decide_mask(b, i, m, if name.ends_with('1') { (taken, next) } else { (next, taken) });
                }
                // A bit that lanes on their way round do not have: the wave goes
                // together as far as here.
                let Some(c) = self.bit(b, i) else { return self.blame(b).map(Some).ok_or_else(unknown) };
                let c = if name.ends_with('0') { self.conds.not(c) } else { c };
                self.decided[b] = Decision::Whole(c);
                return Ok(None);
            }
            "s_cbranch_vccz" | "s_cbranch_vccnz" => VCC,
            _ => EXEC,
        };
        let m = self.mask(b, i, &Operand::Scalar { code: register, dwords: self.words }).ok_or_else(unknown)?.0;
        self.decide_mask(b, i, m, if name.ends_with("nz") { (taken, next) } else { (next, taken) })
    }

    /// `ways`: where the wave goes when some lane has the mask, and when none.
    fn decide_mask(&mut self, b: usize, i: usize, m: Cond, ways: (usize, usize)) -> Result<Option<Again>, Refused> {
        let known = self.conds.and(self.reach[b], self.facts[b]);
        let bit = self.conds.given(m, known);
        let offset = self.at(b, i);
        if !self.whole(bit) && !self.guess.any.contains(&b) && self.waits(b, ways) {
            if let Some(l) = self.g.left(b, ways.1).next()
                && self.guess.apart.insert(l)
            {
                return Ok(Some(self.g.rank[self.g.loops[l].header]));
            }
            // Lanes that are elsewhere may have the mask as well.
            let mask = if self.runs_here(b, m) { bit } else { m };
            self.decided[b] = Decision::Lanes { bit, mask, some: ways.0 };
            return Ok(None);
        }
        let elsewhere = || Refused::not_yet(offset, "a branch on lanes that are elsewhere");
        let Some(any) = self.any(m, b, i) else {
            // A mask joined at a loop's start may be one without the lanes that
            // have left: only then has nobody else to be sent on.
            if let Some(again) = self.without_the_gone(b, i) {
                return Ok(Some(again));
            }
            return self.blame(b).map(Some).ok_or_else(elsewhere);
        };
        let Exit::Branch { taken, .. } = self.blocks[b].exit else { return Ok(None) };
        self.decided[b] = Decision::Whole(if taken == ways.0 { any } else { self.conds.not(any) });
        Ok(None)
    }

    /// Whether lanes without the mask may be taken as already waiting at the
    /// other side: the wave always gets there from the first one.
    fn waits(&self, b: usize, (some, none): (usize, usize)) -> bool {
        let quiet = |t: usize| self.blocks[t].exit == Exit::End && self.blocks[t].insts.is_empty();
        let leaves = self.g.left(b, none).count();
        if leaves > 1 {
            return false;
        }
        let (mut seen, mut stack) = (HashSet::default(), vec![some]);
        while let Some(t) = stack.pop() {
            if t == none || !seen.insert(t) {
                continue;
            }
            if t == b && leaves == 0 || self.blocks[t].exit == Exit::End && !quiet(none) {
                return false;
            }
            stack.extend(&self.g.after[t]);
        }
        true
    }

    /// The condition of a line's lanes, or of a mask it reads, in the shortest
    /// form that is right in its block.
    pub fn short(&mut self, b: usize, c: Cond) -> Cond {
        let known = self.conds.and(self.reach[b], self.facts[b]);
        self.conds.given(c, known)
    }

    /// Where the lanes of a block go.
    pub fn way_out(&mut self, b: usize) -> Way {
        match (self.blocks[b].exit, self.decided[b]) {
            (Exit::End, _) => Way::End,
            (Exit::Jump(t), _) => Way::All(t),
            (Exit::Branch { taken, next }, Decision::Whole(c)) => {
                // The code that follows is the `then` of the source.
                let stays = self.conds.not(c);
                let when = self.short(b, stays);
                Way::Split { when, yes: next, no: taken }
            }
            (Exit::Branch { taken, next }, Decision::Lanes { bit, some, .. }) => {
                let when = self.short(b, bit);
                Way::Split { when, yes: some, no: if some == taken { next } else { taken } }
            }
            (Exit::Branch { next, .. }, Decision::All) => Way::All(next),
        }
    }
}

#[cfg(test)]
#[path = "lanes_tests.rs"]
mod tests;
