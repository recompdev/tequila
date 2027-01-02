//! What the summary says of the bursts, in which everything the card was given was written down: how much that was in a frame, and what was dearest.
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::passes::purpose;
use super::{MIB, Summary, TOLD};
use crate::file::Journal;

/// Lines of each table of the lab.
const LAB_TOLD: usize = 25;

/// From when until when a burst was, of which mark, and its frames.
#[derive(Clone, Copy)]
pub(super) struct Burst {
    pub(super) from: u64,
    pub(super) to: u64,
    pub(super) mark: f64,
    frames: f64,
}

pub(super) fn bursts(journal: &Journal) -> Vec<Burst> {
    let rows = journal.rows("Burst", ["mark", "frames", "lasted"]);
    rows.iter().filter_map(|r| Some(Burst { from: r.time.saturating_sub(r.is[2]? as u64), to: r.time, mark: r.is[0]?, frames: r.is[1]?.max(1.0) })).collect()
}

/// When the journal itself was in the way on purpose: in a burst, and in the lab behind it (whose last frames the card ends a little later). And all that
/// follows a mark until it is done, for on level 5 that is more than the two.
pub(super) fn disturbed(journal: &Journal) -> Vec<(u64, u64)> {
    const LATER: u64 = 500_000_000;
    let lab = journal.rows("Lab", ["lasted"]);
    let lab = lab.iter().filter_map(|r| Some((r.time.saturating_sub(r.is[0]? as u64), r.time + LATER)));
    let done = journal.rows("MarkDone", ["lasted"]);
    let done = done.iter().filter_map(|r| Some((r.time.saturating_sub(r.is[0]? as u64), r.time)));
    bursts(journal).iter().map(|b| (b.from, b.to)).chain(lab).chain(done).collect()
}

/// The names behind numbers of a sort: `drawn by`, `drawn into` or `pass`.
pub(crate) fn names<'a>(journal: &'a Journal, sort: &str) -> HashMap<u64, &'a str> {
    journal.later.iter().filter_map(|(_, what, said)| Some((what.strip_prefix(sort)?.trim_start().parse().ok()?, &**said))).collect()
}

/// `cs=1f.. ps=2e.. CS_A_00c0ffee` without the numbers of programs and the sums, if it has names.
pub fn short(name: &str) -> String {
    let words = || name.split(' ').filter(|word| !["cs=", "ms=", "vs=", "ps="].iter().any(|stage| word.starts_with(stage)));
    let own: Vec<_> = words().map(super::passes::bare).collect();
    if own.iter().any(|word| !["draws", "to"].contains(word) && !word.contains(":f") && !word.starts_with("form:")) { own.join(" ") } else { name.to_owned() }
}

impl Summary<'_> {
    pub(super) fn bursts(&mut self) {
        let all = bursts(self.j);
        if all.is_empty() {
            return;
        }
        let drawn = self.rows("Drawn", ["work", "program", "into", "count", "instances", "thread"]);
        let card = self.rows("CardStretch", ["queue", "pass", "began", "lasted"]);
        let reads = self.rows("ReadDone", ["unpacked", "waited", "disk", "rest"]);
        let [by, into, passes] = ["drawn by", "drawn into", "pass"].map(|sort| names(self.j, sort));
        self.title("Bursts: everything the card was given");
        says!(self, "(Writing it all down slows the game, so these moments are left out of what is said of speed.)");
        for b in all {
            let each = |n: f64| n / b.frames;
            let time = (b.to - b.from) as f64;
            says!(self, "{}, after mark {:.0}: {:.0} frames in {:.2} s.", self.clock(b.from), b.mark, b.frames, time / 1e9);
            let own: Vec<_> = drawn.iter().filter(|r| (b.from..=b.to).contains(&r.time)).collect();
            let computing = own.iter().filter(|r| r.is[0] == Some(6.0)).count();
            let threads: HashSet<u64> = own.iter().filter_map(|r| r.is[5]).map(|n| n as u64).collect();
            says!(self, "  Each frame {:.0} draws and {:.0} dispatches, recorded by {} threads.", each((own.len() - computing) as f64), each(computing as f64), threads.len());
            // (Of the lists around it some are told of too.)
            let at: Vec<_> = card.iter().filter(|r| r.is[2].is_some_and(|began| (b.from as f64..b.to as f64).contains(&began))).collect();
            let mut dear: HashMap<u64, (f64, f64)> = HashMap::new();
            let mut sorts: HashMap<&str, f64> = HashMap::new();
            for r in &at {
                let [_, Some(pass), _, Some(lasted)] = r.is else { continue };
                let one = dear.entry(pass as u64).or_default();
                *one = (one.0 + lasted, one.1 + 1.0);
                *sorts.entry(passes.get(&(pass as u64)).map_or("?", |name| purpose(name))).or_default() += lasted;
            }
            let sorted = |all: Vec<(String, f64, f64)>| {
                let mut all = all;
                all.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                all
            };
            if !at.is_empty() {
                says!(self, "  What the card did, on all queues (ms a frame):");
                for (what, time, _) in sorted(sorts.into_iter().map(|(what, time)| (what.to_owned(), time, 0.0)).collect()).iter().take(TOLD) {
                    says!(self, "    {:6.2}  {what}", each(time / 1e6));
                }
                says!(self, "  The dearest programs (ms a frame, how often):");
                let named = |pass| passes.get(&pass).map_or_else(|| format!("part {pass}"), |name| short(name));
                for (name, time, times) in sorted(dear.into_iter().map(|(pass, (time, times))| (named(pass), time, times)).collect()).iter().take(2 * TOLD) {
                    says!(self, "    {:6.2} {:6.1} x  {name}", each(time / 1e6), each(*times));
                }
            }
            for (title, field, names) in [("The programs that draw most often (draws a frame):", 1, &by), ("What is drawn into most often (draws a frame):", 2, &into)] {
                let mut often: HashMap<u64, f64> = HashMap::new();
                own.iter().filter(|r| r.is[0] != Some(6.0)).filter_map(|r| r.is[field]).for_each(|n| *often.entry(n as u64).or_default() += 1.0);
                if often.is_empty() {
                    continue;
                }
                says!(self, "  {title}");
                let named = |n| names.get(&n).map_or_else(|| format!("number {n}"), |name| short(name));
                for (name, n, _) in sorted(often.into_iter().map(|(of, n)| (named(of), n, 0.0)).collect()).iter().take(TOLD) {
                    says!(self, "    {:6.1}  {name}", each(*n));
                }
            }
            let mut forms: HashMap<&str, f64> = HashMap::new();
            own.iter().filter_map(|r| by.get(&(r.is[1]? as u64))).flat_map(|name| name.split(' ').filter_map(|word| word.strip_prefix("form:"))).for_each(|form| *forms.entry(form).or_default() += 1.0);
            if !forms.is_empty() {
                let said: Vec<_> = sorted(forms.into_iter().map(|(form, n)| (form.to_owned(), n, 0.0)).collect()).iter().map(|(form, n, _)| format!("{form} {:.0}", each(*n))).collect();
                says!(self, "  Of these, with programs in another form than the engine's (a frame): {}.", said.join(", "));
            }
            let own: Vec<_> = reads.iter().filter(|r| (b.from..=b.to).contains(&r.time)).collect();
            if !own.is_empty() {
                let mean = |at: usize| own.iter().filter_map(|r| r.is[at]).sum::<f64>() / own.len() as f64 / 1e6;
                let bytes: f64 = own.iter().filter_map(|r| r.is[0]).sum();
                says!(
                    self,
                    "  {} reads of files, {:.0} MiB unpacked: on average {:.1} ms waiting for a thread, {:.1} at the SSD, {:.1} the rest, mostly unpacking.",
                    own.len(),
                    bytes / MIB,
                    mean(1),
                    mean(2),
                    mean(3)
                );
            }
        }
        says!(self, "Each draw by itself is in the timeline of that moment: tequila-journal <this file.tqj> mark <its number> 5");
    }
}

impl Summary<'_> {
    /// The lab: what each draw cost with the card for itself.
    pub(super) fn lab(&mut self) {
        let labs = self.rows("Lab", ["mark", "frames", "lasted", "draws", "without"]);
        if labs.is_empty() {
            return;
        }
        let drawn = self.rows("DrawAlone", ["mark", "work", "program", "into", "lasted"]);
        let [by, into] = ["drawn by", "drawn into"].map(|sort| names(self.j, sort));
        let name = |of: &HashMap<u64, &str>, n: f64| of.get(&(n as u64)).map_or_else(|| "?".to_owned(), |name| short(name));
        self.title("Lab: what each draw costs with the card for itself");
        says!(self, "(This DISTURBED the game: the card had to end everything before each draw and after it. So these frames are left out of what is said of speed, and their");
        says!(self, "sum is more than a frame costs: usually much runs at the same time. It says which draws are dear by themselves.)");
        for l in &labs {
            let [Some(mark), Some(frames), Some(lasted), Some(draws), Some(without)] = l.is else { continue };
            let own: Vec<_> = drawn.iter().filter(|r| r.is[0] == Some(mark)).collect();
            let sum: f64 = own.iter().filter_map(|r| r.is[4]).sum();
            let frames = frames.max(1.0);
            says!(
                self,
                "{}, after mark {mark:.0}: {frames:.0} frames in {:.2} s, {:.0} draws and dispatches in each; {:.0} of them have their time, {:.2} ms a frame in all{}.",
                self.clock(l.time),
                lasted / 1e9,
                draws / frames,
                own.len() as f64 / frames,
                sum / frames / 1e6,
                if without > 0.0 { format!("; for {without:.0} there was no room") } else { String::new() }
            );
            // (By programs, then by targets: the sum in a frame, how many, the dearest one.)
            for (what, at, of) in [("programs", 2, &by), ("targets", 3, &into)] {
                let mut sums: HashMap<String, (f64, f64, f64)> = HashMap::new();
                for r in &own {
                    let (Some(n), Some(lasted)) = (r.is[at], r.is[4]) else { continue };
                    let s = sums.entry(name(of, n)).or_default();
                    *s = (s.0 + lasted, s.1 + 1.0, s.2.max(lasted));
                }
                let mut sums: Vec<_> = sums.into_iter().collect();
                sums.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then_with(|| a.0.cmp(&b.0)));
                says!(self, "  The dearest {what} (ms a frame, times a frame, the dearest single one in ms):");
                for (name, (time, times, most)) in sums.iter().take(LAB_TOLD) {
                    says!(self, "  {:10.3} {:8.1} {:9.3}  {name}", time / frames / 1e6, times / frames, most / 1e6);
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::tests::session;
    use super::*;
    use crate::UNKNOWN;
    use crate::file::tests::raw;
    use crate::kinds::{CardStretch, Drawn, LongFrame, Mark, ReadDone};

    const S: u64 = 1_000_000_000;
    const MS: u64 = 1_000_000;

    pub(crate) fn some() -> Journal {
        let drawn = |work, program, into| Drawn { list: 3, work, program, into, count: 300, instances: 1, thread: 41 };
        let at = |began, pass, lasted| CardStretch { list: 3, queue: 0, pass, began, lasted };
        let mut journal = session(
            &[
                raw(100 * S, 1, &Mark { mark: 2, pictured: 1 }),
                raw(101 * S, 1, &drawn(1, 1, 3)),
                raw(101 * S + 1, 1, &drawn(1, 1, 3)),
                raw(101 * S + 2, 1, &drawn(6, 2, UNKNOWN)),
                raw(101 * S + 3, 1, &LongFrame { shown: 500, took: 150 * MS, usual: 50 * MS, unexplained: 90 * MS }),
                raw(101 * S + 4, 1, &ReadDone { urgency: 0, file: 1, stored: 1, unpacked: 2 << 20, waited: 30 * MS, disk: 2 * MS, rest: 4 * MS }),
                raw(101 * S + 500 * MS, 1, &crate::kinds::Burst { mark: 2, frames: 2, lasted: S }),
                raw(101 * S + 700 * MS, 1, &at(101 * S, 1, 6 * MS)),
                raw(101 * S + 700 * MS, 1, &at(101 * S + 6 * MS, 2, 3 * MS)),
                // (Of a frame behind it.)
                raw(101 * S + 700 * MS, 1, &at(101 * S + 600 * MS, 2, 400 * MS)),
            ],
            true,
        );
        journal.records.sort_by_key(|r| r.time);
        let fact = |what: &str, said: &str| (101 * S, what.to_owned(), said.to_owned());
        journal.later.extend([
            fact("pass 1", "draws ms=01 ps=02 MS_Tree_00c0ffee PS_Tree_00c0ffee to 1488x832:f10:Target"),
            fact("pass 2", "cs=0000000000000003 CS_BatchCull_00c0ffee"),
            fact("drawn by 1", "ms=01 ps=02 MS_Tree_00c0ffee PS_Tree_00c0ffee form:packed form:trimmed"),
            fact("drawn into 3", "1488x832:f10:Target"),
        ]);
        journal
    }

    #[test]
    fn a_burst_in_plain_words() {
        let journal = some();
        let text = super::super::of(&journal);
        for said in [
            "after mark 2: 2 frames in 1.00 s.",
            "Each frame 1 draws and 0 dispatches, recorded by 1 threads.",
            "      3.00  draws with colours",
            "      1.50  choosing what has to be drawn",
            "      3.00    0.5 x  draws MS_Tree PS_Tree to 1488x832:f10:Target",
            "      1.50    0.5 x  CS_BatchCull",
            "       1.0  MS_Tree PS_Tree",
            "       1.0  1488x832:f10:Target",
            "1 reads of files, 2 MiB unpacked: on average 30.0 ms waiting for a thread",
            "1  mostly a burst, in which the journal wrote everything down",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("drawn by 1") && !text.contains("Everything else"), "{text}");
        // (The two seconds it lay in say nothing of the game's speed.)
        assert_eq!((super::super::numbers(&journal).minutes_in_world * 60.0).round(), 178.0);
    }

    #[test]
    fn the_lab_in_plain_words() {
        let one = |program, into, lasted| crate::kinds::DrawAlone { mark: 2, list: 1, work: 1, program, into, began: 0, lasted };
        let mut journal = some();
        let more = session(
            &[
                raw(103 * S, 1, &crate::kinds::Lab { mark: 2, frames: 2, lasted: S, draws: 5, without: 1 }),
                raw(104 * S, 1, &one(1, 3, 3 * MS)),
                raw(104 * S, 1, &one(1, 3, MS)),
                raw(104 * S, 1, &one(1, UNKNOWN, 2 * MS)),
            ],
            true,
        );
        let facts = std::mem::take(&mut journal.later);
        journal = more;
        journal.later.extend(facts);
        let text = super::super::of(&journal);
        for said in ["after mark 2: 2 frames in 1.00 s, 2 draws and dispatches in each; 2 of them have their time, 3.00 ms a frame in all; for 1 there was no room", "       3.000      1.5     3.000  MS_Tree PS_Tree", "       2.000      1.0     3.000  1488x832:f10:Target"] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        // (The second it lay in, and a little more, say nothing of the game's speed.)
        assert!((super::super::numbers(&journal).minutes_in_world * 60.0).round() < 180.0);
    }

    #[test]
    fn a_name_is_short_if_there_is_one() {
        assert_eq!(short("cs=0000000000000003 CS_BatchCull_00c0ffee"), "CS_BatchCull");
        assert_eq!(short("cs=0000000000000003"), "cs=0000000000000003");
        assert_eq!(short("draws ms=01 to 4x4:f10:Target"), "draws ms=01 to 4x4:f10:Target");
        assert_eq!(short("1488x832:f10:Target"), "1488x832:f10:Target");
    }
}
