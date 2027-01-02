//! What the summary says of level 2: where the threads stood in frames that did not end, what they work in the others, and the card, the SSD and the
//! programs beside that.
use std::collections::HashMap;
use std::fmt::Write as _;

use super::{MIB, Part, Row, Summary, TOLD, Witness, grown, middle, spread};

/// So many places of a stack are told, from the innermost out.
const PLACES: usize = 7;
/// A thread worked in a frame if it did so for this part of it.
const WORKED: f64 = 0.3;
/// So many threads that worked are told of.
const WORKING: usize = 3;
/// A thread fills a processor from here on, in parts of the frame.
const FULL: f64 = 0.85;
const MAIN: f64 = 0.0;
const DRAWS: f64 = 1.0;
const JOURNAL: usize = 9;

/// What one thread did in a frame that was looked at.
struct One {
    thread: f64,
    role: f64,
    worked: f64,
    /// How it stood, and where, in how many looks: most of them first.
    stood: Vec<(f64, f64, f64)>,
}

impl Summary<'_> {
    fn later(&self, what: &str) -> Option<&str> {
        self.j.later.iter().find(|l| l.1 == what).map(|l| &*l.2)
    }

    /// The innermost places of a stack.
    fn stack(&self, n: f64) -> String {
        if n == 0.0 {
            return "a place it did not tell in time".into();
        }
        let Some(all) = self.later(&format!("stack {n}")) else { return "nobody knows where".into() };
        let places: Vec<_> = all.split(" < ").collect();
        let more = if places.len() > PLACES { " < …" } else { "" };
        format!("{}{more}", places[..places.len().min(PLACES)].join(" < "))
    }

    /// Of each frame that was looked at (`long` or a usual one) what its threads did.
    fn looks(&mut self, long: bool) -> Vec<(Row<8>, Vec<One>)> {
        let all = self.rows("LookedAt", ["shown", "long", "took", "first", "looks", "programs", "ready", "hard_faults"]);
        let threads = self.rows("ThreadLook", ["shown", "thread", "role", "standing", "stack", "looks", "worked"]);
        let mut of: HashMap<u64, Vec<One>> = HashMap::new();
        for r in &threads {
            let [Some(shown), Some(thread), Some(role), Some(standing), Some(stack), Some(looks), Some(worked)] = r.is else { continue };
            let ones = of.entry(shown as u64).or_default();
            let at = ones.iter().position(|o| o.thread == thread).unwrap_or_else(|| {
                ones.push(One { thread, role, worked, stood: Vec::new() });
                ones.len() - 1
            });
            ones[at].stood.push((standing, stack, looks));
        }
        let mut told = Vec::new();
        for r in all.into_iter().filter(|r| r.is[1] == Some(f64::from(u8::from(long)))) {
            let mut ones = r.is[0].and_then(|shown| of.remove(&(shown as u64))).unwrap_or_default();
            ones.iter_mut().for_each(|o| o.stood.sort_by(|a, b| b.2.total_cmp(&a.2)));
            told.push((r, ones));
        }
        told
    }

    /// The frames that did not end: who worked meanwhile, and what the two threads waited for that make a frame.
    pub(super) fn looked_at(&mut self) {
        let mut all = self.looks(true);
        let programs = self.rows("ProgramLook", ["shown", "program", "worked"]);
        if all.is_empty() {
            return;
        }
        self.title("Frames that did not end, and what the threads did meanwhile");
        let took: f64 = all.iter().filter_map(|a| a.0.is[2]).sum();
        says!(self, "{} were looked at, {:.0} ms on average.", all.len(), took / 1e6 / all.len() as f64);
        // What most of them have in common, by the bits of role and stack.
        let mut common: HashMap<(u64, u64), usize> = HashMap::new();
        let mut nobody = 0;
        for (r, ones) in &all {
            let took = r.is[2].unwrap_or(0.0);
            nobody += usize::from(!ones.iter().any(|o| o.worked >= WORKED * took));
            for o in ones.iter().filter(|o| o.role == MAIN || o.role == DRAWS) {
                if let Some(&(_, stack, _)) = o.stood.first() {
                    *common.entry((o.role.to_bits(), stack.to_bits())).or_default() += 1;
                }
            }
        }
        says!(self, "In {nobody} of them no thread of the program's worked for even {:.0} % of the time: all of them waited.", WORKED * 100.0);
        let mut common: Vec<_> = common.into_iter().filter(|c| c.1 > 1).collect();
        common.sort_by_key(|&((role, stack), n)| (std::cmp::Reverse(n), role, stack));
        for ((role, stack), n) in common.into_iter().take(6) {
            says!(self, "  {n:3} times {} stood mostly at {}", self.name("role", f64::from_bits(role)), self.stack(f64::from_bits(stack)));
        }
        all.sort_by(|a, b| b.0.is[2].unwrap_or(0.0).total_cmp(&a.0.is[2].unwrap_or(0.0)));
        says!(self, "The longest:");
        for (r, ones) in all.iter().take(TOLD) {
            let [shown, _, Some(took), first, looks, others, ready, faults] = r.is else { continue };
            let ms = |n: Option<f64>| n.unwrap_or(0.0) / 1e6;
            says!(
                self,
                "  {}  {:.0} ms, looked at {:.0} times from {:.0} ms on; other programs worked {:.0} ms; at the most {:.0} threads stood without a processor; {:.0} pages came from the SSD",
                self.clock(r.time),
                took / 1e6,
                looks.unwrap_or(0.0),
                ms(first),
                ms(others),
                ready.unwrap_or(0.0),
                faults.unwrap_or(0.0)
            );
            let mut busy: Vec<_> = programs.iter().filter(|p| p.is[0] == shown).filter_map(|p| Some((p.is[2]?, self.name("program", p.is[1]?)))).collect();
            busy.sort_by(|a, b| b.0.total_cmp(&a.0));
            if !busy.is_empty() {
                let busy: Vec<_> = busy.iter().take(4).map(|p| format!("{} {:.0} ms", p.1, p.0 / 1e6)).collect();
                says!(self, "      other programs: {}", busy.join(", "));
            }
            let mut told: Vec<&One> = ones.iter().filter(|o| o.role == MAIN || o.role == DRAWS).collect();
            told.sort_by(|a, b| a.role.total_cmp(&b.role));
            let mut working: Vec<&One> = ones.iter().filter(|o| o.role != MAIN && o.role != DRAWS && o.worked >= WORKED * took).collect();
            working.sort_by(|a, b| b.worked.total_cmp(&a.worked));
            told.extend(working.into_iter().take(WORKING));
            for o in told {
                let all: f64 = o.stood.iter().map(|s| s.2).sum();
                let name = format!("{} ({:.0})", self.name("role", o.role), o.thread);
                let stood: Vec<_> = o.stood.iter().take(2).map(|s| format!("{:.0} % {} at {}", 100.0 * s.2 / all.max(1.0), self.name("standing", s.0), self.stack(s.1))).collect();
                says!(self, "      {name} worked {:.0} ms: {}", o.worked / 1e6, stood.join("; "));
            }
        }
    }

    /// What the threads work when all is well, and which of them a frame waits for.
    pub(super) fn processor(&mut self) {
        let since = self.played().first().map_or(0, |r| r.time);
        let frames = self.rows("FrameWork", ["took", "main", "draws", "records", "workers", "reads", "others"]);
        let frames: Vec<_> = frames.into_iter().filter(|r| r.time >= since && r.is[0] > Some(0.0)).collect();
        let _ = self.looks(false);
        if frames.is_empty() {
            return;
        }
        self.title("What a frame is made of on the processor");
        let of = |at: usize| middle(frames.iter().filter_map(|r| r.is[at]).collect()) / 1e6;
        for (at, name) in ["the whole frame", "the main thread", "the thread that draws", "the busiest that records", "all workers", "those that read", "all others"].into_iter().enumerate() {
            self.state(Part::Frames, format!("in a usual frame: {name}"), of(at), "ms");
        }
        says!(
            self,
            "A usual frame of {:.1} ms: the main thread worked {:.1} ms, the one that draws {:.1}, the busiest that records {:.1}, all workers {:.1}, those that read {:.1}, all others {:.1}.",
            of(0),
            of(1),
            of(2),
            of(3),
            of(4),
            of(5),
            of(6)
        );
        for (at, name) in [(1, "the main thread"), (2, "the thread that draws"), (3, "one that records")] {
            let full = frames.iter().filter(|r| r.is[at].zip(r.is[0]).is_some_and(|(worked, took)| worked >= FULL * took)).count();
            says!(self, "  in {:.0} % of the frames {name} worked nearly all of the time (then it sets the length)", 100.0 * full as f64 / frames.len() as f64);
        }
        let threads = self.rows("Threads", ["role", "threads", "worked", "busiest", "ready"]);
        for role in 0..=JOURNAL {
            let own: Vec<_> = threads.iter().filter(|r| r.time >= since && r.is[0] == Some(role as f64)).copied().collect();
            if let (Some([_, worked, _]), Some([_, busiest, most]), Some([.., many])) = (spread(&own, 2, since), spread(&own, 3, since), spread(&own, 1, since)) {
                let ready = own.iter().filter(|r| r.is[4] > Some(0.0)).count();
                says!(
                    self,
                    "  {:<24} {many:3.0} of them, {worked:4.0} % of a processor together, the busiest {busiest:.0} % and {most:.0} % at the most; one was without a processor in {:.0} % of the looks",
                    self.name("role", role as f64),
                    100.0 * ready as f64 / own.len().max(1) as f64
                );
            }
        }
    }

    /// Lines for the other areas.
    pub(super) fn parts(&mut self, since: u64) -> Vec<String> {
        let mut lines = Vec::new();
        let rows = self.rows("OtherPrograms", ["program", "worked"]);
        let mut kinds: HashMap<u64, f64> = HashMap::new();
        rows.iter().filter(|r| r.time >= since).for_each(|r| *kinds.entry(r.is[0].unwrap_or(0.0) as u64).or_default() += r.is[1].unwrap_or(0.0));
        let seconds = self.rows("Paging", ["hard", "all", "in_memory"]);
        let looks = seconds.iter().filter(|r| r.time >= since).count().max(1) as f64;
        let mut kinds: Vec<_> = kinds.into_iter().map(|(kind, sum)| (sum / looks, self.name("program", kind as f64))).filter(|k| k.0 >= 1.0).collect();
        kinds.sort_by(|a, b| b.0.total_cmp(&a.0));
        if !kinds.is_empty() {
            self.state(Part::Can, "other programs, of one processor", kinds.iter().map(|k| k.0).sum(), "%");
            let kinds: Vec<_> = kinds.iter().take(6).map(|k| format!("{} {:.0} %", k.1, k.0)).collect();
            lines.push(format!("Other programs, of one processor: {}.", kinds.join(", ")));
        }
        let rows = self.rows("CardState", ["power", "limit", "clock", "most_clock", "memory_clock", "slowed", "asked"]);
        if let Some([_, clock, _]) = spread(&rows, 2, since) {
            let of = |at| spread(&rows, at, since).unwrap_or([f64::NAN; 3]);
            let ([_, power, most], [_, limit, _], [.., highest], [_, asked, longest]) = (of(0), of(1), of(3), of(6));
            lines.push(format!(
                "The card took {power:.0} W on average and {most:.0} at the most, of {limit:.0} it may take. It ran at {clock:.0} MHz of {highest:.0}. (Asking for that took {:.1} ms, {:.1} at the most.)",
                asked / 1e6,
                longest / 1e6
            ));
            let own: Vec<u64> = rows.iter().filter(|r| r.time >= since).filter_map(|r| Some(r.is[5]? as u64)).collect();
            let part = |bit: usize| 100.0 * own.iter().filter(|s| **s >> bit & 1 != 0).count() as f64 / own.len().max(1) as f64;
            for bit in 0..16 {
                let name = self.name("slowed", bit as f64);
                self.one_of(Part::Card, format!("clock held down: {name}"), part(bit), "%", Witness::Has("CardState"));
            }
            self.state(Part::Card, "power it took", power, "W");
            self.state(Part::Card, "clock", clock, "MHz");
            let held: Vec<_> = (0..16).map(|bit| (part(bit), bit)).filter(|p| p.0 >= 0.5).map(|(part, bit)| format!("{} {part:.0} % of the time", self.name("slowed", bit as f64))).collect();
            lines.push(if held.is_empty() { "Nothing held its clock down.".into() } else { format!("What held its clock down: {}.", held.join(", ")) });
        }
        let rows = self.rows("CardPace", ["worked", "without", "times", "longest"]);
        if let Some([worked, without, ..]) = grown(&rows, since).filter(|all| all[0] > 0.0) {
            let longest = spread(&rows, 3, since).map_or(0.0, |[.., most]| most);
            lines.push(format!("The card had no work of ours for {:.0} % of the time between its lists, {:.0} ms at the longest.", 100.0 * without / (worked + without), longest / 1e6));
        }
        if let Some([hard, _, _]) = grown(&seconds, since) {
            let [least, usual, _] = spread(&seconds, 2, since).unwrap_or([f64::NAN; 3]);
            lines.push(format!("Pages that had to come from the SSD: {hard:.0}. Of the game {:.0} MiB were in the PC's memory on average, {:.0} at the least.", usual / MIB, least / MIB));
        }
        let rows = self.rows("ReadStages", ["waited", "disk", "rest", "urgent", "soon", "sometime", "longest_wait", "longest_disk", "longest_rest"]);
        if let Some([waited, disk, rest, urgent, soon, sometime, ..]) = grown(&rows, since) {
            let each = |time: f64| time / 1e6 / (urgent + soon + sometime).max(1.0);
            self.state(Part::Ssd, "a read waited for a thread", each(waited), "ms");
            self.state(Part::Ssd, "a read was at the SSD", each(disk), "ms");
            self.state(Part::Ssd, "a read: the rest, mostly unpacking", each(rest), "ms");
            let most = |at| spread(&rows, at, since).map_or(0.0, |[.., most]| most / 1e6);
            lines.push(format!(
                "A read waited {:.1} ms for a thread ({:.0} at the most), was {:.1} at the SSD ({:.0}), and the rest, mostly unpacking, took {:.1} ({:.0}). {urgent:.0} were urgent, {soon:.0} soon, {sometime:.0} for some time.",
                each(waited),
                most(6),
                each(disk),
                most(7),
                each(rest),
                most(8)
            ));
        }
        let rows = self.rows("SlowRead", ["file", "waited", "disk", "rest"]);
        let slow: Vec<_> = rows.iter().filter(|r| r.time >= since).collect();
        self.events(Part::Ssd, "reads needed soon that took 100 ms or longer", slow.len() as f64, Witness::Asked("SlowRead"));
        if !slow.is_empty() {
            let mostly = |at: usize| slow.iter().filter(|r| (1..4).all(|other| r.is[at] >= r.is[other])).count();
            lines.push(format!("{} reads somebody needed soon took 100 ms or longer: {} mostly waited for a thread, {} for the SSD, {} were mostly unpacked.", slow.len(), mostly(1), mostly(2), mostly(3)));
        }
        let rows = self.rows("Readers", ["threads", "most_working", "most_waiting", "worked"]);
        if let (Some([.., worked]), Some(last)) = (grown(&rows, since), rows.last()) {
            let threads = last.is[0].unwrap_or(0.0).max(1.0);
            let time = last.time.saturating_sub(super::from(&rows, since).map_or(0, |r| r.time)).max(1) as f64;
            let own: Vec<_> = rows.iter().filter(|r| r.time >= since).collect();
            let full = own.iter().filter(|r| r.is[1] >= Some(threads)).count();
            let most = own.iter().filter_map(|r| r.is[2]).fold(0.0, f64::max);
            let busy = 100.0 * worked / time / threads;
            self.state(Part::Ssd, "the threads that read: at work", busy, "%");
            self.state(Part::Ssd, "the threads that read: reads that waited at once, at the most", most, "count");
            lines.push(format!(
                "{threads:.0} threads read the files. They were at work {busy:.0} % of the time, all at once at some point in {full} of {} looks, and at the most {most:.0} reads waited for one.",
                own.len()
            ));
        }
        let rows = self.rows("ReadsAgain", ["again", "again_bytes"]);
        if let Some([again, bytes]) = grown(&rows, since) {
            self.events(Part::Ssd, "pieces read more than once", again, Witness::Has("ReadsAgain"));
            lines.push(format!("Read more than once: {again:.0} pieces, {:.0} MiB.", bytes / MIB));
        }
        let rows = self.rows("ProgramWait", ["source", "took", "at_work"]);
        let own: Vec<_> = rows.iter().filter(|r| r.time >= since).collect();
        self.events(Part::Shaders, "draws that waited 20 ms or longer for a program", own.len() as f64, Witness::Asked("ProgramWait"));
        if !own.is_empty() {
            let longest = own.iter().filter_map(|r| r.is[1]).fold(0.0, f64::max);
            self.state(Part::Shaders, "the longest wait for a program", longest / 1e6, "ms");
            let longest = own.iter().filter_map(|r| r.is[1]).fold(0.0, f64::max);
            let compiled = own.iter().filter(|r| r.is[0] == Some(1.0)).count();
            let stood = own.iter().filter(|r| r.is[2] < Some(50.0)).count();
            lines.push(format!(
                "{} times a draw waited 20 ms or longer for a program, {:.0} ms at the most: {compiled} had to be compiled, and in {stood} the thread that made it stood still for more than half of the time.",
                own.len(),
                longest / 1e6
            ));
        }
        lines.extend(self.drives_work(since));
        lines
    }
}


#[cfg(test)]
mod tests {
    use super::super::of;
    use super::super::tests::session;
    use crate::file::tests::raw;
    use crate::kinds::{CardPace, CardState, FrameWork, LookedAt, OtherPrograms, Paging, ProgramLook, ProgramWait, ReadStages, SlowRead, ThreadLook, Threads};

    const S: u64 = 1_000_000_000;
    const MS: u64 = 1_000_000;

    #[test]
    fn a_frame_that_did_not_end_says_who_worked_and_who_waited() {
        let look = |thread, role, standing, stack, looks, worked| ThreadLook { shown: 7, thread, role, standing, reason: 0, stack, looks, first: 0, last: 0, worked: worked * MS };
        let more = [
            raw(100 * S, 7, &LookedAt { shown: 7, long: 1, took: 400 * MS, first: 100 * MS, looks: 10, programs: 90 * MS, ready: 2, hard_faults: 33, asking: 0, meeting: 0, looking: 0, cost: MS }),
            raw(100 * S, 7, &ProgramLook { shown: 7, program: 5, worked: 88 * MS }),
            raw(100 * S, 7, &look(11, 0, 2, 1, 9, 3)),
            raw(100 * S, 7, &look(11, 0, 0, 2, 1, 3)),
            raw(100 * S, 7, &look(12, 1, 2, 1, 10, 1)),
            raw(100 * S, 7, &look(13, 5, 0, 2, 10, 390)),
            raw(100 * S, 7, &look(14, 3, 2, 1, 10, 0)),
        ];
        let text = of(&session(&more, true));
        for said in [
            "1 were looked at, 400 ms on average.",
            "In 0 of them no thread of the program's worked",
            "400 ms, looked at 10 times from 100 ms on; other programs worked 90 ms; at the most 2 threads stood without a processor; 33 pages came from the SSD",
            "other programs: program 5 88 ms",
            "role 0 (11) worked 3 ms: 90 % standing 2 at nobody knows where; 10 % standing 0 at",
            "role 1 (12) worked 1 ms",
            "role 5 (13) worked 390 ms: 100 % standing 0",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("role 3 (14)"), "one that neither works nor makes the frame is left out\n{text}");
    }

    #[test]
    fn the_parts_of_a_frame_have_their_lines() {
        let mut more = Vec::new();
        for s in [20, 100, 180u64] {
            more.push(raw(s * S, s, &FrameWork { shown: s, took: 50 * MS, main: 45 * MS, draws: 20 * MS, records: 10 * MS, workers: 90 * MS, reads: 5 * MS, others: 8 * MS }));
            more.push(raw(s * S, s, &Threads { role: 0, threads: 1, worked: 90.0, busiest: 90.0, ready: u64::from(s == 20) }));
            more.push(raw(s * S, s, &OtherPrograms { program: 4, programs: 2, worked: 12.0 }));
            more.push(raw(s * S, s, &Paging { hard: s, all: 9 * s, in_memory: 5000 << 20 }));
            more.push(raw(s * S, s, &CardState { power: 150.0, limit: 160.0, clock: 2500.0, most_clock: 3000.0, memory_clock: 9000.0, slowed: if s == 20 { 0 } else { 4 }, fan: 50.0, asked: MS }));
            more.push(raw(s * S, s, &CardPace { worked: s * 900 * MS, without: s * 100 * MS, times: s, longest: s * MS }));
            more.push(raw(s * S, s, &ReadStages { waited: s * MS, disk: 2 * s * MS, rest: 3 * s * MS, urgent: s, soon: 0, sometime: 0, longest_wait: MS, longest_disk: 70 * MS, longest_rest: MS }));
        }
        more.push(raw(100 * S, 1, &SlowRead { urgency: 0, file: 1, stored: 1, unpacked: 1, waited: 10 * MS, disk: 100 * MS, rest: MS }));
        more.push(raw(100 * S, 1, &ProgramWait { first: 1, second: 2, source: 0, took: 58 * MS, at_work: 24.0 }));
        let text = of(&session(&more, true));
        for said in [
            "A usual frame of 50.0 ms: the main thread worked 45.0 ms, the one that draws 20.0",
            "in 100 % of the frames the main thread worked nearly all of the time",
            "in 0 % of the frames the thread that draws",
            "one was without a processor in 33 % of the looks",
            "Other programs, of one processor: program 4 12 %.",
            "The card took 150 W on average and 150 at the most, of 160 it may take. It ran at 2500 MHz of 3000.",
            "What held its clock down: slowed 2 67 % of the time.",
            "The card had no work of ours for 10 % of the time between its lists, 180 ms at the longest.",
            "Pages that had to come from the SSD: 160. Of the game 5000 MiB",
            "A read waited 1.0 ms for a thread (1 at the most), was 2.0 at the SSD (70), and the rest, mostly unpacking, took 3.0 (1).",
            "1 reads somebody needed soon took 100 ms or longer: 0 mostly waited for a thread, 1 for the SSD, 0 were mostly unpacked.",
            "1 times a draw waited 20 ms or longer for a program, 58 ms at the most: 0 had to be compiled, and in 1 the thread that made it stood still",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("NaN"), "{text}");
    }
}
