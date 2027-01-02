//! What the summary says of who asked for memory, of buffers whose bytes were looked at, and of the lab's look at a single buffer.
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::burst::names;
use super::{MIB, Row, Summary, TOLD, burst::short, memory::time};

/// Places of the way to where something was made that are told of.
const WAY: usize = 5;

impl Summary<'_> {
    /// Who asked for each large buffer, the last time one was made at its address.
    pub(super) fn askers(&mut self) -> HashMap<u64, String> {
        let made = self.rows("BufferMade", ["buffer", "by"]);
        let by = names(self.j, "made by");
        let name = |n: f64| by.get(&(n as u64)).map(|way| way.split(" < ").take(WAY).collect::<Vec<_>>().join(" < "));
        made.iter().filter_map(|r| Some((r.is[0]? as u64, format!("asked for by {}", name(r.is[1]?)?)))).collect()
    }

    /// Whether a program can get at a large buffer by the number of a view, which nobody hears.
    pub(super) fn numbered(&mut self) -> HashMap<u64, String> {
        let views = self.rows("ByNumber", ["buffer", "read", "write"]);
        let said = |read: f64, write: f64| match (read, write) {
            (0.0, 0.0) => "no view by number shows it: no program can get there unheard that way".to_owned(),
            _ => format!("programs can get there unheard, by a number out of the game's data: {read:.0} views that read, {write:.0} that can write"),
        };
        views.iter().filter_map(|r| Some((r.is[0]? as u64, said(r.is[1]?, r.is[2]?)))).collect()
    }

    /// Whether the bytes of those nobody was heard to use change.
    pub(super) fn rewritten(&mut self) -> HashMap<u64, String> {
        let looks = self.rows("BytesChange", ["buffer", "looks", "parts", "ever", "empty", "first", "last", "between"]);
        let said = |is: [f64; 8]| {
            let [_, looks, parts, ever, empty, first, last, between] = is;
            let empty = match empty {
                0.0 => String::new(),
                _ if empty == parts => ", and all of it is noughts".into(),
                _ => format!(", {empty:.0} of {parts:.0} parts are noughts"),
            };
            if looks < 2.0 {
                format!("its bytes were looked at once{empty}")
            } else if ever == 0.0 {
                format!("its bytes did not change between {looks:.0} looks in {}{empty}", time(between))
            } else {
                let (first, last) = (first as u64, last as u64 + 0x1_0000);
                format!("SOMEBODY WRITES IT: {ever:.0} of {parts:.0} parts changed between {looks:.0} looks, from +{first:#x} to +{last:#x}{empty}")
            }
        };
        looks.iter().filter_map(|r| Some((r.is[0]? as u64, said(r.is.map(|n| n.unwrap_or(0.0)))))).collect()
    }

    /// The raw files, the watched buffer and the one that was taken away.
    pub(super) fn watched(&mut self) {
        let saved = self.rows("RawSaved", ["mark", "which", "rows", "bytes", "covers", "lost"]);
        let watched = self.rows("Watched", ["mark", "buffer", "bytes", "spots", "draws", "changed", "without"]);
        let wrote = self.rows("WroteThere", ["mark", "buffer", "program", "order", "list", "at", "was", "is"]);
        let taken = self.rows("TakenAway", ["mark", "buffer", "bytes", "pieces", "frames", "back"]);
        let done = self.rows("MarkDone", ["mark", "lasted"]);
        if [saved.len(), watched.len(), taken.len(), done.len()] == [0; 4] {
            return;
        }
        self.title("What was kept of each mark");
        for r in &saved {
            let [Some(mark), Some(which), Some(rows), Some(bytes), covers, lost] = r.is else { continue };
            let what = ["draws of the seconds before", "draws of its burst", "things these had bound"].get(which as usize).copied().unwrap_or("rows");
            let lost = lost.filter(|&n| n > 0.0).map_or(String::new(), |n| format!("; no room for {n:.0} more"));
            says!(self, "  Mark {mark:.0}: {rows:.0} {what}, {:.0} MiB, {}{lost}", bytes / MIB, time(covers.unwrap_or(0.0)));
        }
        let by = names(self.j, "drawn by");
        for r in &watched {
            let is = r.is.map(|n| n.unwrap_or(0.0));
            says!(
                self,
                "  Mark {:.0}: buffer {:#x} ({:.0} MiB) was looked at in {:.0} places before and after each of {:.0} draws and dispatches: {:.0} changed \
                 something there.",
                is[0], is[1] as u64, is[2] / MIB, is[3], is[4], is[5]
            );
            if is[6] > 0.0 {
                says!(self, "    There was no room to look at {:.0} more.", is[6]);
            }
            let own: Vec<_> = wrote.iter().filter(|w| w.is[0] == r.is[0] && w.is[1] == r.is[1]).collect();
            // (The same bytes became the same others in two lists: the card was at both, and it is one change.)
            let mut lists: HashMap<[u64; 3], HashSet<u64>> = HashMap::new();
            let change = |w: &Row<8>| [w.is[5], w.is[6], w.is[7]].map(|n| n.unwrap_or(0.0) as u64);
            own.iter().for_each(|w| _ = lists.entry(change(w)).or_default().insert(w.is[4].unwrap_or(0.0) as u64));
            let twice = lists.values().filter(|lists| lists.len() > 1).count();
            if twice > 0 {
                says!(
                    self,
                    "    {twice} of these {} changes were seen in several lists the card worked at together. One of the programs made such a change, or something \
                     beside them; the others only ran meanwhile.",
                    lists.len()
                );
            }
            let mut who: HashMap<u64, (u64, f64, u64, u64)> = HashMap::new();
            for w in own {
                let [_, _, Some(program), Some(order), _, Some(at), ..] = w.is else { continue };
                let one = who.entry(program as u64).or_insert((0, order, at as u64, 0));
                *one = (one.0 + 1, one.1.min(order), one.2.min(at as u64), one.3 + u64::from(lists[&change(w)].len() == 1));
            }
            let mut who: Vec<_> = who.into_iter().collect();
            who.sort_by(|a, b| b.1.0.cmp(&a.1.0).then(a.0.cmp(&b.0)));
            for (program, (times, order, at, alone)) in who.iter().take(TOLD) {
                let name = by.get(program).map_or_else(|| format!("program {program}"), |name| short(name));
                says!(self, "    {times:5} x {name} (first as number {order:.0}, from +{at:#x} on; {alone} of them in no other list)");
            }
        }
        for r in &taken {
            let is = r.is.map(|n| n.unwrap_or(0.0));
            says!(
                self,
                "  Mark {:.0}: buffer {:#x} ({:.0} MiB) had no memory for {:.0} frames; {:.0} of its {:.0} pieces came back. `pictures {:.0}` holds the picture \
                 meanwhile against the one before.",
                is[0], is[1] as u64, is[2] / MIB, is[4], is[5], is[3], is[0]
            );
        }
        for r in &done {
            if let [Some(mark), Some(lasted)] = r.is {
                says!(self, "  Mark {mark:.0} was done {} after the press.", time(lasted));
            }
        }
        self.unfinished(&done);
        if watched.iter().any(|r| r.is[5] == Some(0.0)) {
            self.missing.push("the watched buffer: what was written between the places that were looked at, and by copies and clears, which are no draws".into());
        }
    }

    /// The marks that have less than was asked for: the game was closed meanwhile, or the one before was still at work.
    fn unfinished(&mut self, done: &[Row<2>]) {
        let bursts = self.rows("Burst", ["mark"]);
        for r in self.rows("Mark", ["mark"]) {
            let Some(mark) = r.is[0].filter(|_| done.iter().all(|d| d.is[0] != r.is[0])) else { continue };
            if bursts.iter().any(|b| b.is[0] == r.is[0]) {
                says!(self, "  Mark {mark:.0} was not done yet when the journal ended: what is missing of it was never written.");
            } else if !bursts.is_empty() {
                says!(self, "  Mark {mark:.0} has its picture and the seconds before it only: the mark before was not done, or the journal ended at once.");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::file::tests::raw;
    use crate::kinds::{BufferMade, Burst, ByNumber, BytesChange, Mark, MarkDone, RawSaved, TakenAway, Watched, WroteThere};
    use crate::summary::{of, tests::session};

    #[test]
    fn a_mark_says_what_was_kept_and_who_wrote() {
        const S: u64 = 1_000_000_000;
        let mut journal = session(
            &[
                raw(20 * S, 1, &RawSaved { mark: 1, which: 0, rows: 500, bytes: 3 << 20, covers: 10 * S, lost: 0 }),
                raw(20 * S, 1, &Watched { mark: 1, buffer: 0x1000, bytes: 64 << 20, spots: 16, draws: 900, changed: 2, without: 0 }),
                raw(20 * S, 1, &WroteThere { mark: 1, buffer: 0x1000, list: 1, work: 6, program: 3, into: 0, order: 40, spots: 2, at: 0x20, was: 0, is: 5 }),
                raw(20 * S, 1, &WroteThere { mark: 1, buffer: 0x1000, list: 1, work: 6, program: 3, into: 0, order: 30, spots: 1, at: 0x40, was: 0, is: 5 }),
                raw(20 * S, 1, &WroteThere { mark: 1, buffer: 0x1000, list: 2, work: 5, program: 4, into: 0, order: 50, spots: 1, at: 0x40, was: 0, is: 5 }),
                raw(20 * S, 1, &TakenAway { mark: 1, buffer: 0x1000, bytes: 64 << 20, pieces: 1024, frames: 20, back: 1024 }),
                raw(21 * S, 1, &MarkDone { mark: 1, lasted: 9 * S }),
            ],
            true,
        );
        journal.later.push((1, "drawn by 3".into(), "cs=0000000000000001 CS_Zero".into()));
        let text = of(&journal);
        assert!(text.contains("Mark 1: 500 draws of the seconds before, 3 MiB"), "{text}");
        assert!(text.contains("2 x CS_Zero (first as number 30, from +0x20 on; 1 of them in no other list)"), "{text}");
        assert!(text.contains("1 of these 2 changes were seen in several lists"), "{text}");
        assert!(text.contains("had no memory for 20 frames; 1024 of its 1024 pieces came back"), "{text}");
    }

    #[test]
    fn a_mark_that_was_not_done_says_so() {
        const S: u64 = 1_000_000_000;
        let mark = |at: u64, mark| raw(at * S, 1, &Mark { mark, pictured: 1 });
        let burst = |at: u64, mark| raw(at * S, 1, &Burst { mark, frames: 9, lasted: S });
        let all = [mark(20, 1), burst(22, 1), raw(40 * S, 1, &MarkDone { mark: 1, lasted: 20 * S }), mark(60, 2), burst(62, 2), mark(64, 3)];
        let text = of(&session(&all, true));
        assert!(text.contains("Mark 1 was done 20 s after") && !text.contains("Mark 1 was not"), "{text}");
        assert!(text.contains("Mark 2 was not done yet when the journal ended"), "{text}");
        assert!(text.contains("Mark 3 has its picture and the seconds before it only"), "{text}");
        assert!(!of(&session(&[mark(20, 1)], true)).contains("Mark 1 "), "a level without bursts has nothing to finish");
    }

    #[test]
    fn a_large_buffer_says_who_asked_for_it_and_whether_it_changes() {
        const S: u64 = 1_000_000_000;
        let by_number = |buffer, read, write| raw(60 * S, 1, &ByNumber { buffer, bytes: 8 << 20, read, write, view: 7 });
        let look = |ever, looks| BytesChange { buffer: 0x1000, bytes: 8 << 20, looks, parts: 128, ever, now: 0, empty: 0, first: 0, last: 0x1_0000, between: 60 * S };
        let made = BufferMade { buffer: 0x1000, bytes: 8 << 20, what: 2, bound: 8, by: 2, object: 9 };
        let looks = [raw(30 * S, 1, &look(0, 3)), raw(60 * S, 1, &look(2, 6))];
        let [first, second] = looks;
        let mut journal = session(&[raw(S, 1, &made), first, second, by_number(0x1000, 3, 1), by_number(0x2000, 0, 0)], true);
        journal.later.push((1, "made by 2".into(), "+1a2 < +3b4".into()));
        let mut s = crate::summary::said(&journal);
        assert_eq!(s.numbered()[&0x1000], "programs can get there unheard, by a number out of the game's data: 3 views that read, 1 that can write");
        assert!(s.numbered()[&0x2000].starts_with("no view by number"));
        assert_eq!(s.askers()[&0x1000], "asked for by +1a2 < +3b4");
        assert_eq!(s.rewritten()[&0x1000], "SOMEBODY WRITES IT: 2 of 128 parts changed between 6 looks, from +0x0 to +0x20000");
    }
}
