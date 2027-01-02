//! Masks where ways meet, round loops and after them.

use super::*;

impl Lanes<'_> {
    /// What a number says as a mask, or a condition bit, in a block after it,
    /// with whether it may be a number.
    pub(super) fn cond_of(&mut self, n: Num, block: usize) -> Option<(Cond, bool)> {
        self.cond_by(n, block, None)
    }

    /// The same where the wave comes to the block from `by`.
    fn cond_by(&mut self, n: Num, block: usize, by: Option<usize>) -> Option<(Cond, bool)> {
        if n == NEVER {
            return None;
        }
        let (mut c, weak) = match (self.masks[n.0 as usize], self.scc[n.0 as usize]) {
            (Some(m), _) => (m.cond, m.weak),
            (_, Some(Scc::Is(c))) => (c, false),
            _ => return None,
        };
        for l in self.g.left(self.g.home(n), block).collect::<Vec<_>>() {
            c = self.after_loop(c, l, block, by)?;
        }
        Some((c, weak))
    }

    /// Whether the atom has another answer in every turn of the loop.
    fn turns_with(&self, l: usize, atom: u32) -> bool {
        let block = match self.atoms[atom as usize] {
            Atom::Line { block, .. } | Atom::Any { block, .. } | Atom::Counted { block, .. } | Atom::Kept { block, .. } | Atom::Turn { block, .. } | Atom::Here { block } => block,
            Atom::Stays { looped } | Atom::Left { looped, .. } => self.g.loops[looped].header,
        };
        self.g.loops[l].has[block]
    }

    /// The ways out of a loop whose lanes are not in the wave's last turn when
    /// it comes from there to `block`, from `by` if that is known: no way leads
    /// there behind them in the same turn, or the whole wave took them.
    fn gone_before(&self, l: usize, block: usize, by: Option<usize>) -> Vec<(usize, usize)> {
        let g = self.g;
        let header = g.loops[l].header;
        let to = by.unwrap_or(block);
        let comes = |from: usize| {
            let (mut seen, mut stack) = (HashSet::default(), g.after[from].clone());
            while let Some(b) = stack.pop() {
                // Behind the header is the next turn.
                if b == header || !seen.insert(b) {
                    continue;
                }
                if b == to {
                    return true;
                }
                stack.extend(&g.after[b]);
            }
            false
        };
        let through = |(from, t): (usize, usize)| match by {
            Some(p) if g.loops[l].has[p] => (from, t) == (p, block),
            _ => t == to || comes(t),
        };
        let whole = |from: usize| matches!(self.decided[from], Decision::Whole(_));
        self.leaves(l).into_iter().filter(|&w| !through(w) && (whole(w.0) || !comes(w.0) && w.0 != to)).collect()
    }

    /// A condition of the inside of a loop, read in `block` after it.
    fn after_loop(&mut self, c: Cond, l: usize, block: usize, by: Option<usize>) -> Option<Cond> {
        let inside = self.conds.atoms(c).iter().any(|&a| self.turns_with(l, a));
        if !self.guess.apart.contains(&l) || !inside {
            return Some(c);
        }
        let stays = self.known.get(&Atom::Stays { looped: l }).copied()?;
        let away = self.conds.with(c, stays, false);
        let header = self.g.loops[l].header;
        for a in self.conds.atoms(away) {
            let kept = matches!(self.atoms[a as usize], Atom::Kept { block, .. } if block == header);
            if self.turns_with(l, a) && !kept {
                return None;
            }
        }
        let gone = self.gone_before(l, block, by);
        let side = self.side_places(l).ok()?;
        let mut own = vec![None; side.len()];
        // What every lane takes out of the loop, if it is one answer.
        let (mut one, mut several) = (None, false);
        for (from, to) in self.leaves(l) {
            let late = !gone.contains(&(from, to));
            let (leaving, facts) = self.way(from, to);
            let mut short = self.conds.given(c, leaving);
            // Lanes that never came into the loop have no such mask.
            let entered = self.entered[l].0;
            let has = self.conds.and(c, facts);
            if self.conds.implies(has, entered) {
                short = self.conds.and(short, entered);
            }
            let settled = !self.conds.atoms(short).iter().any(|&a| self.turns_with(l, a));
            if let Some(k) = side.iter().position(|&t| t == to)
                && (settled || !late)
            {
                several = true;
                if !late {
                    continue;
                }
                if own[k].is_some_and(|o| o != short) {
                    return None;
                }
                own[k] = Some(short);
                continue;
            }
            let now = self.kept_values(away, header, leaving)?;
            let then = self.conds.replace(away, &now);
            if late && !self.same(then, c, leaving) {
                return None;
            }
            let last = self.conds.given(then, leaving);
            several |= self.conds.atoms(last).iter().any(|&a| self.turns_with(l, a)) || *one.get_or_insert(last) != last;
            // In the order of the atoms: a table gives them in another one each run,
            // and the order of the keeps is the order of their lines.
            let mut now: Vec<(u32, Cond)> = now.into_iter().collect();
            now.sort_unstable_by_key(|&(atom, _)| atom);
            for (atom, cond) in now {
                self.add_keep(Keep { from, to, atom, cond });
            }
        }
        let mut c = away;
        if let (Some(last), false) = (one, several) {
            c = self.conds.choose(self.entered[l].0, last, c);
        }
        for (&t, own) in side.iter().zip(own).rev() {
            let left = self.atom(Atom::Left { looped: l, to: t });
            c = self.conds.choose(left, own.unwrap_or(away), c);
        }
        Some(c)
    }

    /// What the kept masks in `c` hold for the lanes that leave.
    fn kept_values(&mut self, c: Cond, header: usize, leaving: Cond) -> Option<HashMap<u32, Cond>> {
        let g = self.g;
        let mut now = HashMap::default();
        let mut open = self.conds.atoms(c);
        while let Some(a) = open.pop() {
            let Atom::Kept { block, phi } = self.atoms[a as usize] else { continue };
            if block != header || now.contains_key(&a) {
                continue;
            }
            let mut value = None;
            for (k, &p) in g.before[header].iter().enumerate().filter(|&(_, &p)| g.goes_back(p, header)) {
                let (arg, _) = self.cond_of(g.phis[header][phi].args[k], p)?;
                let arg = self.conds.given(arg, leaving);
                if value.is_some_and(|v| v != arg) {
                    return None;
                }
                value = Some(arg);
            }
            open.extend(self.conds.atoms(value?));
            now.insert(a, value?);
        }
        Some(now)
    }

    pub(super) fn add_keep(&mut self, k: Keep) {
        if !self.keeps.contains(&k) {
            self.keeps.push(k);
        }
    }

    /// The condition of a mask that several ways bring. Without one the number
    /// is no mask, and whoever reads it as one refuses.
    pub(super) fn join(&mut self, b: usize, k: usize) -> Result<(), Refused> {
        let g = self.g;
        let phi = &g.phis[b][k];
        if !phi.reg.is_scalar() && !phi.reg.is_spilled() {
            return Ok(());
        }
        // Whether some lane had a mask, joined with other condition bits.
        for &n in phi.args.iter().filter(|&&n| n != NEVER) {
            if let (Some(Scc::Any(m)), Origin::Line { block, line }) = (self.scc[n.0 as usize], g.origin[n.0 as usize])
                && let Some(c) = self.any(m, block, line)
            {
                self.scc[n.0 as usize] = Some(Scc::Is(c));
            }
        }
        let mut ways = Vec::new();
        for (&p, &n) in g.before[b].iter().zip(&phi.args).filter(|&(&p, &n)| n != NEVER && !g.goes_back(p, b)) {
            ways.push((p, n, self.way_in(p, b)?));
        }
        // Nobody comes a way: the branch asks for lanes that always run. Where
        // nobody comes any way, the lines are still read, and the mask is one.
        let nobody = |w: &(usize, Num, (Cond, Cond))| w.2 == (Cond::NEVER, Cond::NEVER);
        if !ways.iter().all(nobody) {
            ways.retain(|w| !nobody(w));
        }
        let (mut args, mut weak, mut highs) = (Vec::new(), true, 0);
        for (p, n, (reach, facts)) in ways {
            let found = match self.cond_by(n, b, Some(p)) {
                Some((c, w)) => Some((c, w, self.is_high(n))),
                None => self.cond_through(n, p, b, facts),
            };
            let Some((c, w, high)) = found else { return Ok(()) };
            weak &= w;
            highs += usize::from(high);
            args.push((c, reach, facts));
        }
        if args.is_empty() || highs != 0 && highs != args.len() {
            return Ok(());
        }
        let cond = match self.header_of(b) {
            Some(l) => self.join_loop(b, k, l, &args),
            None => self.join_ways(b, &args),
        };
        let Some(cond) = cond else { return Ok(()) };
        let n = phi.num.0 as usize;
        if phi.reg == Reg::SCC {
            self.scc[n] = Some(Scc::Is(cond));
        } else {
            self.masks[n] = Some(Mask { cond, weak, high: highs != 0 });
        }
        Ok(())
    }

    fn is_high(&self, n: Num) -> bool {
        self.masks[n.0 as usize].is_some_and(|m| m.high)
    }

    /// A number joined in `p` from ways that do not agree, read by who goes on
    /// to `b`: the compiler leaves a register as it is where the wave never
    /// goes on from there. `facts`: of the way from `p` to `b`.
    fn cond_through(&mut self, n: Num, p: usize, b: usize, facts: Cond) -> Option<(Cond, bool, bool)> {
        let g = self.g;
        let Some(&Origin::Phi { block, phi }) = g.origin.get(n.0 as usize) else { return None };
        if block != p || self.header_of(p).is_some() || g.left(p, b).next().is_some() {
            return None;
        }
        let (mut args, mut weak, mut highs) = (Vec::new(), true, 0);
        for (&q, &a) in g.before[p].iter().zip(&g.phis[p][phi].args) {
            let (reach, own) = self.way_in(q, p).ok()?;
            let own = self.conds.and(own, facts);
            if own == Cond::NEVER {
                continue;
            }
            let (c, w) = self.cond_by(a, p, Some(q))?;
            weak &= w;
            highs += usize::from(self.is_high(a));
            args.push((c, reach, own));
        }
        if args.is_empty() || highs != 0 && highs != args.len() {
            return None;
        }
        Some((self.join_ways(p, &args)?, weak, highs != 0))
    }

    /// `(condition, reach, facts)` per way: one condition that agrees with
    /// each of them in every lane, also in those that are elsewhere.
    fn join_ways(&mut self, b: usize, args: &[(Cond, Cond, Cond)]) -> Option<Cond> {
        let mut tries: Vec<Cond> = args.iter().map(|a| a.0).collect();
        tries.extend([self.reach[b], Cond::NEVER, Cond::ALWAYS]);
        for by_facts in [true, false] {
            let mut c = args[args.len() - 1].0;
            for a in args[..args.len() - 1].iter().rev() {
                c = self.conds.choose(if by_facts { a.2 } else { a.1 }, a.0, c);
            }
            tries.push(c);
        }
        tries.into_iter().find(|&t| args.iter().all(|a| self.same(t, a.0, a.2)))
    }

    fn join_loop(&mut self, b: usize, k: usize, l: usize, args: &[(Cond, Cond, Cond)]) -> Option<Cond> {
        let g = self.g;
        let reg = g.phis[b][k].reg;
        let before = self.join_ways(b, args);
        let (reach, facts) = self.entered[l];
        let all_in = before.is_some_and(|c| self.same(c, reach, facts));
        // Some lanes may pass through the loop without running in it.
        let fewer = !all_in
            && before.is_some_and(|c| {
                let runs = self.conds.and(c, facts);
                self.conds.implies(runs, reach)
            });
        let start = match self.is_exec(reg) {
            true if fewer => Joined::FixedHere,
            true => Joined::Reach,
            false if all_in => Joined::Reach,
            false => Joined::Fixed,
        };
        match *self.guess.joined.entry((b, reg)).or_insert(start) {
            Joined::Reach => Some(self.reach[b]),
            Joined::Fixed => before,
            Joined::FixedHere => before.map(|c| self.conds.and(self.reach[b], c)),
            Joined::KeptHere => {
                let kept = self.kept(b, k);
                Some(self.conds.and(self.reach[b], kept))
            }
            Joined::Turn => Some(self.atom(Atom::Turn { block: b, phi: k })),
            Joined::Kept => {
                let kept = self.kept(b, k);
                // A lane that never comes in has what it had.
                Some(before.map_or(kept, |c| self.conds.choose(reach, kept, c)))
            }
            Joined::Number => None,
        }
    }

    /// The atom of a mask that is carried round a loop. Both halves of a mask are
    /// one condition.
    fn kept(&mut self, b: usize, k: usize) -> Cond {
        let phis = &self.g.phis[b];
        let reg = phis[k].reg;
        let low = (self.words == 2 && reg.0 % 2 == 1).then(|| Reg(reg.0 - 1));
        let own = low.and_then(|r| phis.iter().position(|p| p.reg == r)).unwrap_or(k);
        self.atom(Atom::Kept { block: b, phi: own })
    }

    /// The next guess for a mask, for both halves of one at once: until the
    /// other had its turn they would be no mask.
    fn guess_next(&mut self, h: usize, reg: Reg, next: Joined) {
        let old = self.guess.joined.insert((h, reg), next);
        let other = Reg(reg.0 ^ 1);
        if self.words == 2 && reg != Reg::SCC && old.is_some() && self.guess.joined.get(&(h, other)).copied() == old {
            self.guess.joined.insert((h, other), next);
        }
    }

    /// The next guess for the mask a branch asks for, where a loop's start joins
    /// it and it was taken with the lanes that have left. `None`: no such mask.
    pub(super) fn without_the_gone(&mut self, b: usize, i: usize) -> Option<Again> {
        let g = self.g;
        for &(reg, n) in &g.lines[b][i].reads {
            let Some(&Origin::Phi { block, .. }) = g.origin.get(n.0 as usize) else { continue };
            let next = match self.guess.joined.get(&(block, reg)) {
                Some(Joined::Fixed) => Joined::FixedHere,
                Some(Joined::Kept) => Joined::KeptHere,
                _ => continue,
            };
            self.guess_next(block, reg, next);
            return Some(g.rank[block]);
        }
        None
    }

    /// The guesses about a loop hold on every way into its header.
    pub(super) fn prove_loop(&mut self, l: usize) -> Result<Option<Again>, Refused> {
        let g = self.g;
        let h = g.loops[l].header;
        let again = Ok(Some(g.rank[h]));
        for (w, &p) in g.before[h].iter().enumerate() {
            let back = g.goes_back(p, h);
            let (reach, facts) = if back { self.way(p, h) } else { self.way_in(p, h)? };
            for (k, phi) in g.phis[h].iter().enumerate() {
                let taken = match (self.masks[phi.num.0 as usize], self.scc[phi.num.0 as usize]) {
                    (Some(m), _) => m.cond,
                    (_, Some(Scc::Is(c))) => c,
                    _ => continue,
                };
                if phi.args[w] == NEVER {
                    continue;
                }
                let how = self.guess.joined.get(&(h, phi.reg)).copied().unwrap_or(Joined::Fixed);
                let Some((arg, _)) = self.cond_of(phi.args[w], if back { p } else { h }) else {
                    self.guess_next(h, phi.reg, Joined::Number);
                    return again;
                };
                if matches!(how, Joined::Kept | Joined::KeptHere | Joined::Turn) {
                    let kept = if how == Joined::Turn { taken } else { self.kept(h, k) };
                    if let Some((atom, ..)) = self.conds.split(kept) {
                        // Of the lanes that go this way.
                        let known = self.conds.and(reach, facts);
                        let cond = self.conds.given(arg, known);
                        self.add_keep(Keep { from: p, to: h, atom, cond });
                    }
                }
                // Lanes that should have waited before the loop came in with the wave.
                if !back && how == Joined::Reach && !self.same(arg, reach, facts) {
                    let more = Refused::not_yet(self.at(h, 0), "a loop that lanes enter that are elsewhere");
                    return self.blame(h).map(Some).ok_or(more);
                }
                let (right, next) = match how {
                    Joined::Reach => (!back || self.same(arg, reach, facts), Joined::Fixed),
                    Joined::Fixed => (!back || self.same(arg, taken, facts), Joined::FixedHere),
                    Joined::FixedHere => {
                        let of = if back { taken } else { arg };
                        let here = self.conds.and(reach, of);
                        (self.same(arg, here, facts), Joined::Kept)
                    }
                    Joined::Kept => {
                        // Lanes that have left find the mask as they left it.
                        let gone = self.conds.not(self.reach[h]);
                        let gone = self.conds.and(gone, facts);
                        let of_wave = phi.reg == Reg::SCC;
                        (!back || self.same(arg, taken, gone), if of_wave { Joined::Turn } else { Joined::KeptHere })
                    }
                    Joined::KeptHere => {
                        let here = self.conds.and(reach, arg);
                        (self.same(arg, here, facts), Joined::Number)
                    }
                    Joined::Turn => (self.whole(arg), Joined::Number),
                    Joined::Number => (true, Joined::Number),
                };
                if !right {
                    self.guess_next(h, phi.reg, next);
                    return again;
                }
            }
        }
        Ok(None)
    }
}
