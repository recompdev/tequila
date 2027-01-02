//! The statements as blocks.
//!
//! Blocks are begun in the order of the lines: `if` gives condition, then,
//! else, join; a loop gives head, body, latch, exit. A head has two ways in,
//! the way from above and the latch, so a loop has one jump back. A block
//! nothing leads to is never begun.
//!
//! The present content of each join is kept while the lines are walked; where
//! ways meet with different contents, a phi has them if somebody still reads it.

mod access;
pub mod entry;
mod lanes;
mod ops;
mod rays;
mod signature;
mod stage_io;
mod starts;
mod textures;
mod value;
mod view;

use super::format::{Bin, Block, Module, Term, V};
use super::{Host, Lowered, Refused, Says, no_rule};
use crate::clean::{Body, Clean, Join, Loop, Op, ResourceId, Scalar, Stage, Stmt, Value, each_line};
use crate::live::{Live, Set, has, live};
use ops::Ops;
use signature::Signatures;
pub(in crate::write) use signature::comes_wide;
pub(super) use starts::places as from_zero;
pub(in crate::write) use textures::{Texel, has_texels, texels};
use view::Views;

/// The parts of a value, [`NOTHING`] past its width.
type Parts = [V; 4];
const NOTHING: V = V::Const(u32::MAX);

/// One way into a block, with what every join holds on it.
struct Way {
    from: Block,
    joins: Vec<V>,
}

struct Frame {
    name: Loop,
    latch: Block,
    exit: Block,
    again: Vec<Way>,
    out: Vec<Way>,
}

struct Emit<'a> {
    p: &'a Clean,
    host: &'a dyn Host,
    o: Ops<'a>,
    /// The parts of each value made so far; constants are not here.
    made: Vec<Parts>,
    /// The first part of each join in `joins`.
    join_at: Vec<u32>,
    /// What each part of each join holds here.
    joins: Vec<V>,
    /// Each part of a join before anything is stored in it, and its zero.
    nobody: Vec<V>,
    zeros: Vec<V>,
    /// Which joins are read past each place.
    live: Live,
    loops: Vec<Frame>,
    views: Views<'a>,
    /// Group memory, once a line touches it, and the bytes of an element.
    group: Option<(V, u32)>,
    /// The arrays of the program some line reads, and what they are of.
    tables: Vec<(ResourceId, V, Scalar)>,
    /// The ray queries of the program.
    queries: Vec<rays::Asked>,
    /// Which parts of the interface are read and written.
    signatures: Signatures,
    says: Says,
    /// A pixel program that runs once for each sample.
    per_sample: bool,
    /// The place in the triangle, or the values of its vertices, are read.
    barycentrics: bool,
}

/// Writes `p` to `m`, and answers what the container still needs. `lowered`:
/// what is known of it after the passes.
pub(super) fn program<'a>(
    p: &'a Clean,
    lowered: &'a Lowered,
    host: &'a dyn Host,
    m: &'a mut Module,
) -> Result<entry::Entry, Refused> {
    let Lowered { says, places, from_zero, texels } = lowered;
    let signatures = Signatures::of(p)?;
    let void = m.void();
    let main = m.function("main", void, &[], None);
    let start = m.new_block();
    m.begin(start);
    let mut e = Emit {
        p,
        host,
        o: Ops::new(m),
        made: vec![[NOTHING; 4]; p.values.len()],
        join_at: Vec::with_capacity(p.joins.len()),
        joins: Vec::new(),
        nobody: Vec::new(),
        zeros: Vec::new(),
        live: live(p),
        loops: Vec::new(),
        views: Views::new(places, texels),
        group: None,
        tables: Vec::new(),
        queries: Vec::new(),
        signatures,
        says: *says,
        per_sample: false,
        barycentrics: false,
    };
    for (&ty, &place) in p.joins.iter().zip(from_zero) {
        e.join_at.push(e.nobody.len() as u32);
        let of = value::component(e.o.m, ty.scalar);
        let zero = value::zero(e.o.m, ty.scalar);
        let nobody = if place { zero } else { e.o.m.undef(of) };
        e.nobody.extend((0..ty.width).map(|_| nobody));
        e.zeros.extend((0..ty.width).map(|_| zero));
    }
    e.joins.clone_from(&e.nobody);
    e.start()?;
    e.unwritten()?;
    if e.body(p.main)? {
        e.o.m.end(Term::Ret);
    }
    Ok(entry::describe(e, main))
}

impl Emit<'_> {
    /// The lanes come in fours that share a 2x2 square of pixels.
    fn has_quads(&self) -> bool {
        matches!(self.p.stage, Stage::Pixel { .. })
    }

    /// Everything the program starts with: the inputs some line reads, and the
    /// views that are one for the whole program.
    fn start(&mut self) -> Result<(), Refused> {
        let p = self.p;
        let mut read = Vec::new();
        let mut accesses = Vec::new();
        each_line(p, p.main, &mut |s| match s {
            Stmt::Let(v) | Stmt::Do(v) => {
                if let Op::Access(a) = p.def(v).op {
                    accesses.push((p.access(a), p.def(v)));
                }
                p.each_arg(v, |a| read.push(a));
            }
            Stmt::Set(_, v) | Stmt::If { when: v, .. } => read.push(v),
            _ => {}
        });
        read.retain(|&v| matches!(p.def(v).op, Op::Input(_)));
        read.sort_unstable();
        read.dedup();
        if self.says.rows_unnamed && !(read.is_empty() && accesses.is_empty()) {
            self.unknown_zero()?;
        }
        self.inputs(&read)?;
        self.queries(&accesses);
        self.first_views(&accesses)
    }

    /// Reads the 0 that keeps the rows of constants from the driver, in the block
    /// every line comes after.
    fn unknown_zero(&mut self) -> Result<(), Refused> {
        let Some(zero) = self.host.unknown_zero() else {
            return no_rule("a row of constants the driver may not know, and no word of the host for it", u32::MAX);
        };
        let h = self.views.words(&mut self.o, zero.word, 1);
        let first = self.o.m.i32(0);
        let row = self.o.constant_row(h, first, false);
        let word = self.o.m.extract(row, 0);
        let shift = self.o.m.i32(zero.shift);
        self.o.unknown_zero = Some(self.o.m.bin(Bin::LShr, word, shift));
        Ok(())
    }

    /// Writes the lines of a body; whether control comes to its end.
    fn body(&mut self, b: Body) -> Result<bool, Refused> {
        let p = self.p;
        let (scope, rows, traced) = (self.views.open(), self.o.rows.len(), self.traces_known());
        let mut goes_on = true;
        for &s in p.body(b) {
            match s {
                Stmt::Let(v) | Stmt::Do(v) => self.define(v)?,
                Stmt::Set(j, v) => self.set(j, v),
                Stmt::If { when, then, other } => goes_on = self.choice(when, [then, other])?,
                Stmt::Loop { name, body } => goes_on = self.turns(name, body)?,
                Stmt::Break(l) => goes_on = self.leave(l, true),
                Stmt::Continue(l) => goes_on = self.leave(l, false),
                Stmt::Return => {
                    self.o.m.end(Term::Ret);
                    goes_on = false;
                }
                Stmt::Kill => self.kill(),
            }
            if !goes_on {
                break;
            }
        }
        self.views.close(scope);
        self.o.rows.truncate(rows);
        self.forget_traces(&traced);
        Ok(goes_on)
    }

    /// The places of join `j` in `joins`.
    fn places(&self, j: Join) -> std::ops::Range<usize> {
        let at = self.join_at[j.0 as usize] as usize;
        at..at + usize::from(self.p.joins[j.0 as usize].width)
    }

    /// What join `j` holds here.
    fn held(&self, j: Join) -> Parts {
        let mut out = [NOTHING; 4];
        for (o, k) in out.iter_mut().zip(self.places(j)) {
            *o = self.joins[k];
        }
        out
    }

    fn set(&mut self, j: Join, v: Value) {
        for (n, k) in self.places(j).enumerate() {
            self.joins[k] = self.part(v, n);
        }
    }

    fn choice(&mut self, when: Value, arms: [Body; 2]) -> Result<bool, Refused> {
        let p = self.p;
        if arms.iter().all(|&b| p.body(b).is_empty()) {
            return Ok(true);
        }
        let join = self.o.m.new_block();
        let blocks = arms.map(|b| if p.body(b).is_empty() { join } else { self.o.m.new_block() });
        let from = self.o.m.current();
        let when = self.part(when, 0);
        self.o.m.end(Term::CondBr(when, blocks[0], blocks[1]));
        let before = std::mem::take(&mut self.joins);
        let start = self.o.m.place();
        let mut ways = Vec::with_capacity(2);
        for (arm, block) in arms.into_iter().zip(blocks) {
            self.joins.clone_from(&before);
            if block == join {
                ways.push(Way { from, joins: std::mem::take(&mut self.joins) });
                continue;
            }
            self.o.m.begin(block);
            if self.body(arm)? {
                ways.push(self.go(join));
            }
        }
        let live = std::mem::take(&mut self.live.after[arms[0].0 as usize]);
        Ok(self.meet(join, &ways, &live, start))
    }

    fn turns(&mut self, name: Loop, body: Body) -> Result<bool, Refused> {
        let again = std::mem::take(&mut self.live.start[body.0 as usize]);
        let after = std::mem::take(&mut self.live.after[body.0 as usize]);
        let start = self.o.m.place();
        let (head, latch, exit) = (self.o.m.new_block(), self.o.m.new_block(), self.o.m.new_block());
        let before = self.go(head);
        self.o.m.begin(head);
        self.forget(&again);
        let mut set = Vec::new();
        each_line(self.p, body, &mut |s| {
            if let Stmt::Set(j, _) = s
                && has(&again, j.0 as usize)
            {
                set.extend(self.places(j));
            }
        });
        set.sort_unstable();
        set.dedup();
        for &k in &set {
            let ty = self.o.m.type_of(self.joins[k]);
            self.joins[k] = self.o.m.phi(ty);
        }
        let phis: Vec<V> = set.iter().map(|&k| self.joins[k]).collect();
        self.loops.push(Frame { name, latch, exit, again: Vec::new(), out: Vec::new() });
        let falls_through = self.body(body)?;
        let mut frame = self.loops.pop().expect("pushed above");
        if falls_through {
            frame.again.push(self.go(latch));
        }
        let turns = self.meet(latch, &frame.again, &again, start);
        if turns {
            self.o.m.end(Term::Br(head));
        }
        for (&k, phi) in set.iter().zip(phis) {
            let ways = [(self.stored(before.joins[k], k), before.from), (self.stored(self.joins[k], k), latch)];
            self.o.m.set_phi(phi, &ways[..1 + usize::from(turns)]);
        }
        Ok(self.meet(exit, &frame.out, &after, start))
    }

    /// Goes to the exit or to the next turn of a loop; nothing follows.
    fn leave(&mut self, l: Loop, out: bool) -> bool {
        let at = self.loops.iter().rposition(|f| f.name == l).expect("checked: inside the loop it names");
        let way = self.go(if out { self.loops[at].exit } else { self.loops[at].latch });
        let frame = &mut self.loops[at];
        if out { frame.out.push(way) } else { frame.again.push(way) }
        false
    }

    /// Ends the open block with a jump, and answers the way it is.
    fn go(&mut self, to: Block) -> Way {
        let from = self.o.m.current();
        self.o.m.end(Term::Br(to));
        Way { from, joins: self.joins.clone() }
    }

    /// Begins `block`, where `ways` meet; false where there is none. A join
    /// needs a phi there if it is one of `live` and holds different things.
    /// `start`: the place where the ways parted.
    fn meet(&mut self, block: Block, ways: &[Way], live: &Set, start: u32) -> bool {
        let Some(first) = ways.first() else { return false };
        self.o.m.begin(block);
        self.joins.clone_from(&first.joins);
        self.forget(live);
        for j in (0..self.p.joins.len()).filter(|&j| has(live, j)) {
            for k in self.places(Join(j as u32)) {
                self.joins[k] = self.one(ways, k, start).unwrap_or_else(|| {
                    let ty = self.o.m.type_of(first.joins[k]);
                    let phi = self.o.m.phi(ty);
                    let values: Vec<(V, Block)> = ways.iter().map(|w| (self.stored(w.joins[k], k), w.from)).collect();
                    self.o.m.set_phi(phi, &values);
                    phi
                });
            }
        }
        true
    }

    /// Joins nobody needs from here on hold nothing: what one way brought may
    /// not be there for the others, and would be kept for no reader.
    fn forget(&mut self, live: &Set) {
        for j in (0..self.p.joins.len()).filter(|&j| !has(live, j)) {
            let at = self.places(Join(j as u32));
            self.joins[at.clone()].copy_from_slice(&self.nobody[at]);
        }
    }

    /// What a phi takes for part `k` from a way that brings `v`: zero where
    /// nothing was stored. The driver's code for a way that brings an undefined
    /// value holds more registers.
    fn stored(&self, v: V, k: usize) -> V {
        if v == self.nobody[k] { self.zeros[k] } else { v }
    }

    /// What all ways bring that bring something, if it is one thing and was
    /// there before they parted. Nobody depends on what the others hold.
    fn one(&mut self, ways: &[Way], k: usize, start: u32) -> Option<V> {
        let ty = self.o.m.type_of(ways[0].joins[k]);
        let nobody = self.o.m.undef(ty);
        let one = ways.iter().map(|w| w.joins[k]).find(|&v| v != nobody).unwrap_or(nobody);
        if ways.iter().all(|w| w.joins[k] == one) {
            return Some(one);
        }
        let before = !matches!(one, V::Inst(i) if i >= start);
        (before && ways.iter().all(|w| [one, nobody].contains(&w.joins[k]))).then_some(one)
    }
}
