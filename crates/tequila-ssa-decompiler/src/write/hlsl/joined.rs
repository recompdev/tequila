//! Variables that are the components of one: `color.x`, `color.y` and
//! `color.z` get their values together, in every branch, and mostly from the
//! components of vectors. The text is written once with a variable for each
//! join; what was put into them there says which ones belong together.

use super::expr::CHOICE;
use super::vectors::{laid, renamed};
use super::*;

/// The joins that are components of one variable: `j2.y` for the fourth.
pub(super) type Called = HashMap<Join, String>;

/// What was put into a join: the body, how often it had been set there, the
/// text.
pub(super) type Put = (Body, Join, String);

/// The components `texts` are, as far as they say. `Err`: they are not of one
/// variable.
fn letters(texts: &[String]) -> Result<Option<Vec<char>>, ()> {
    if let Some((_, l)) = laid(texts, |_| None) {
        return Ok(Some(l));
    }
    let bare = |t: &String| !t.contains(|c: char| c.is_alphabetic() && !matches!(c, 'e' | 'x')) || t.starts_with("asfloat(0x");
    if texts.iter().all(|t| *t == texts[0]) || texts.iter().all(bare) { Ok(None) } else { Err(()) }
}

/// The letter of each of `members` in one variable, if they are one.
fn one(members: &[Join], puts: &HashMap<Join, Vec<(Body, String)>>) -> Option<Vec<char>> {
    let sites = puts[&members[0]].len();
    let texts = |k: usize| members.iter().map(|j| puts[j][k].1.clone()).collect::<Vec<_>>();
    let mut known: Option<Vec<char>> = None;
    for k in 0..sites {
        // Each one's own old value says nothing about which it is.
        let bare: Vec<String> = texts(k).iter().zip(members).map(|(t, j)| renamed(t, &join_name(*j), "own")).collect();
        if let Some((_, l)) = laid(&bare, |_| None) {
            if known.as_ref().is_some_and(|x| *x != l) {
                return None;
            }
            known = Some(l);
        }
    }
    let known = known?;
    for k in 0..sites {
        // What they had before, in the same order.
        let own = |t: String| members.iter().zip(&known).fold(t, |t, (j, c)| renamed(&t, &join_name(*j), &format!("own.{c}")));
        let l = letters(&texts(k).into_iter().map(own).collect::<Vec<_>>()).ok()?;
        if l.is_some_and(|l| l != known) {
            return None;
        }
    }
    Some(known)
}

/// The joins of a program that are components, by what the text puts into them.
pub(super) fn together(p: &Clean, put: &[Put], called: &Called) -> Called {
    let mut puts: HashMap<Join, Vec<(Body, String)>> = HashMap::default();
    for (b, j, t) in put {
        puts.entry(*j).or_default().push((*b, t.clone()));
    }
    let mut out = called.clone();
    loop {
        let mut left: Vec<Join> = puts.keys().copied().filter(|j| !out.contains_key(j)).collect();
        left.sort_by_key(|j| j.0);
        let before = out.len();
        while !left.is_empty() {
            let first = left.remove(0);
            let sites = |j: Join| puts[&j].iter().map(|x| x.0).collect::<Vec<_>>();
            if p.joins[first.0 as usize].width > 1 {
                continue;
            }
            let mut members = vec![first];
            for &k in &left {
                if members.len() < 4 && p.joins[k.0 as usize] == p.joins[first.0 as usize] && sites(k) == sites(first) {
                    members.push(k);
                    if one(&members, &puts).is_none() {
                        members.pop();
                    }
                }
            }
            if members.len() < 2 {
                continue;
            }
            let Some(own) = one(&members, &puts) else { continue };
            left.retain(|j| !members.contains(j));
            let mut order: Vec<usize> = (0..members.len()).collect();
            order.sort_by_key(|&k| "xyzw".find(own[k]));
            for (c, &k) in "xyzw".chars().zip(&order) {
                let name = format!("{}.{c}", join_name(first));
                for (_, t) in puts.values_mut().flatten() {
                    *t = renamed(t, &join_name(members[k]), &name);
                }
                out.insert(members[k], name);
            }
        }
        // A group shows others, that take their values from it.
        if out.len() == before {
            return out;
        }
    }
}

/// `name = text`, as a person writes it.
fn assignment(name: &str, text: &str) -> String {
    let more = [" + ", " - ", " * "].into_iter().find_map(|op| {
        let rest = text.strip_prefix(&format!("{name}{op}"))?;
        let whole = rest.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.'));
        whole.then(|| format!("{name} {}= {rest};", op.trim()))
    });
    match more {
        Some(t) if t == format!("{name} += 1;") => format!("++{name};"),
        Some(t) => t,
        None => format!("{name} = {text};"),
    }
}

impl Writer<'_> {
    pub(super) fn join(&self, j: Join) -> String {
        self.called.get(&j).cloned().unwrap_or_else(|| join_name(j))
    }

    /// The variables of the joins that are read, with their types.
    pub(super) fn join_lines(&self) -> Vec<String> {
        let mut out = vec![];
        for (j, ty) in self.p.joins.iter().enumerate().filter(|(j, _)| self.joined[*j]) {
            let name = self.join(Join(j as u32));
            match name.split_once('.') {
                None => out.push(format!("{} {name};", type_name(*ty))),
                Some((own, "x")) => {
                    let n = self.called.values().filter(|c| c.split_once('.').is_some_and(|c| c.0 == own)).count();
                    out.push(format!("{} {own};", type_name(Ty::of(ty.scalar, n as u8))));
                }
                Some(_) => {}
            }
        }
        out
    }

    /// The line that sets a join, or all components of a variable at once.
    pub(super) fn set(&mut self, b: Body, i: usize, deep: usize, out: &mut String) -> Result<(), Unwritten> {
        let lines = self.p.body(b);
        let Stmt::Set(j, v) = lines[i] else { return Ok(()) };
        if !self.joined[j.0 as usize] {
            return Ok(());
        }
        self.put.push((b, j, self.text(v, CHOICE)?));
        let pad = "    ".repeat(deep);
        if let Some(all) = self.site(b, i)? {
            if all.iter().any(|x| x.0 > i) {
                return Ok(());
            }
            let values: Vec<Value> = all.iter().map(|x| x.1).collect();
            let name = self.join(j);
            let own = name.split('.').next().unwrap_or(&name);
            let _ = writeln!(out, "{pad}{}", assignment(own, &self.vector(&values)?));
            return Ok(());
        }
        let _ = writeln!(out, "{pad}{}", assignment(&self.join(j), &self.text(v, CHOICE)?));
        Ok(())
    }

    /// The lines beside line `i` that set the components of its variable, in
    /// their order, if one line can stand for them where the last one is.
    fn site(&self, b: Body, i: usize) -> Result<Option<Vec<(usize, Value)>>, Unwritten> {
        let lines = self.p.body(b);
        let Stmt::Set(j, _) = lines[i] else { return Ok(None) };
        let Some((own, _)) = self.called.get(&j).and_then(|c| c.split_once('.')) else { return Ok(None) };
        let sets = |s: &Stmt| matches!(s, Stmt::Set(..));
        let from = lines[..i].iter().rposition(|s| !sets(s)).map_or(0, |k| k + 1);
        let to = lines[i..].iter().position(|s| !sets(s)).map_or(lines.len(), |k| i + k);
        let mut all: Vec<(Option<usize>, usize, Value)> = vec![];
        for (k, s) in lines.iter().enumerate().take(to).skip(from) {
            if let Stmt::Set(j, v) = *s
                && let Some(c) = self.called.get(&j)
                && let Some((name, c)) = c.split_once('.')
                && name == own
            {
                // By the place of the letter: `w` is the last, not the first.
                all.push(("xyzw".find(c), k, v));
            }
        }
        all.sort();
        let n = self.called.values().filter(|c| c.split_once('.').is_some_and(|c| c.0 == own)).count();
        if all.len() != n || all.windows(2).any(|w| w[0].0 == w[1].0) {
            return Ok(None);
        }
        // What a component takes must not change before the last one.
        let last = all.iter().map(|x| x.1).max().unwrap_or(i);
        for &(_, k, v) in &all {
            let text = self.text(v, CHOICE)?;
            for s in &lines[k..last] {
                if let Stmt::Set(other, _) = *s {
                    let name = self.join(other);
                    if !name.starts_with(&format!("{own}.")) && renamed(&text, &name, "") != text {
                        return Ok(None);
                    }
                }
            }
        }
        Ok(Some(all.into_iter().map(|x| (x.1, x.2)).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn called(puts: &[(u32, u32, &str)], joins: usize) -> Vec<String> {
        let mut p = crate::build::Build::new([1; 3]).finish();
        p.joins = vec![Ty::F32; joins];
        let put: Vec<Put> = puts.iter().map(|&(b, j, t)| (Body(b), Join(j), t.to_string())).collect();
        let c = together(&p, &put, &Called::default());
        (0..joins as u32).map(|j| c.get(&Join(j)).cloned().unwrap_or_else(|| join_name(Join(j)))).collect()
    }

    #[test]
    fn components_set_together_are_one_variable() {
        let two = [(1, 0, "v3.y"), (1, 1, "v3.x"), (2, 0, "0.0"), (2, 1, "0.0")];
        assert_eq!(called(&two, 2), ["j0.y", "j0.x"]);
        // Added up in a loop, and the other pair out of the first.
        let sums = [
            (0, 0, "0.0"), (0, 1, "0.0"), (1, 0, "j0 + v3.x"), (1, 1, "j1 + v3.y"),
            (2, 2, "j0 * 0.5"), (2, 3, "j1 * 0.5"),
        ];
        assert_eq!(called(&sums, 4), ["j0.x", "j0.y", "j2.x", "j2.y"]);
    }

    #[test]
    fn others_stay_apart() {
        // Set in other branches; other components in another branch.
        assert_eq!(called(&[(1, 0, "v3.x"), (2, 1, "v3.y")], 2), ["j0", "j1"]);
        assert_eq!(called(&[(1, 0, "v3.x"), (1, 1, "v3.y"), (2, 0, "v4.y"), (2, 1, "v4.x")], 2), ["j0", "j1"]);
        assert_eq!(called(&[(1, 0, "0.0"), (1, 1, "1.0")], 2), ["j0", "j1"]);
    }
}
