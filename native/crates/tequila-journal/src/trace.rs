//! A journal as a timeline: what lay beside what in time. In the format of Chrome's traces, which <https://ui.perfetto.dev> opens (it reads the file in the
//! browser and sends it nowhere).
//!
//! A record says when it was written, and that is when what it tells of was over: so it began as long before as it took. What threads did in a long
//! frame is told from the beginning of that frame. Two things at once on one line lie in lanes, one below the other.
//!
//! A whole session has a hundred thousand changes of trees and textures. Then only those large on the screen have a mark, and a curve says how many there
//! were; of a short part all have one, and of a burst each draw.
use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::file::{Journal, Record};
use crate::summary::burst::{names, short};
use crate::summary::{amount, clock, purpose};

const MS: u64 = 1_000_000;
const SECOND: u64 = 1000 * MS;
/// In a whole session a change has a mark from this size on, in pixels on the screen or in bytes that are missing.
const LARGE: f64 = 80.0;
const LARGE_BYTES: f64 = (4 << 20) as f64;

/// The groups of lines, from the top on.
const GROUPS: [&str; 10] = [
    "Curves",
    "Frames",
    "Threads in long frames",
    "SSD",
    "Graphics programs",
    "What changed",
    "What was said",
    "Textures on their way",
    "Burst: when the card was at what",
    "Burst: what each thread gave the card",
];
const CURVES: usize = 0;
const FRAMES: usize = 1;
const THREADS: usize = 2;
const SSD: usize = 3;
const PROGRAMS: usize = 4;
const CHANGES: usize = 5;
const SAID: usize = 6;
const WAYS: usize = 7;
const CARD: usize = 8;
const GIVEN: usize = 9;
/// A texture that was on its way for so long is shown: in a whole session, and in a part.
const LONG_WAYS: [u64; 2] = [1000 * MS, 50 * MS];

/// The lines' numbers begin after this one: the viewer calls a line "main thread" that has the number of its group.
const AFTER: usize = 100;

/// Curves: their name, the kind, its fields, and what one of their unit is.
const LINES: [(&str, &str, &[&str], f64); 8] = [
    ("card's memory, MiB", "CardMemory", &["used", "budget"], 1048576.0),
    ("what is in it, MiB", "CardPools", &["files", "targets", "buffers", "rays", "free"], 1048576.0),
    ("moved out of the card, MiB", "CardMemory", &["moved_out"], 1048576.0),
    ("PC's memory, MiB", "Ram", &["game", "free"], 1048576.0),
    ("streamed, MiB", "Streamed", &["used", "budget"], 1048576.0),
    ("card, %", "CardWork", &["busy"], 1.0),
    ("processor, %", "ProcessorWork", &["game", "all"], 1.0),
    ("speed of the camera, m/s", "Place", &["speed"], 1.0),
];

/// What happened at one moment, and the field that says how large it was: in pixels, in bytes, or none (then each is worth a mark).
const DOTS: [(&str, &str); 11] = [
    ("Mark", ""),
    ("TreeChange", "size"),
    ("ObjectChange", "size"),
    ("ThingChange", "size"),
    ("LampShadow", "size"),
    ("TextureChange", "missing"),
    ("NotReflected", ""),
    ("MirrorChange", "size"),
    ("SunJump", ""),
    ("HistoryLost", ""),
    ("WrongFree", ""),
];

/// A text between quotation marks.
fn text(s: &str) -> String {
    let mut to = String::with_capacity(s.len() + 2);
    to.push('"');
    for c in s.chars() {
        match c {
            '"' | '\\' => to.extend(['\\', c]),
            c if c < ' ' => {
                let _ = write!(to, "\\u{:04x}", c as u32);
            }
            c => to.push(c),
        }
    }
    to.push('"');
    to
}

/// Nanoseconds as the format has them: microseconds, to the last digit.
fn time(ns: u64) -> String {
    format!("{}.{:03}", ns / 1000, ns % 1000)
}

type Said = Vec<(String, String)>;

fn args(all: &Said) -> String {
    all.iter().map(|(what, said)| format!("{}:{}", text(what), text(said))).collect::<Vec<_>>().join(",")
}

/// Something that lasted, on a line of a group.
struct Span {
    group: usize,
    line: String,
    from: u64,
    to: u64,
    name: String,
    args: Said,
    /// Its parts, one after the other.
    parts: Vec<(&'static str, u64)>,
}

struct Trace<'a> {
    j: &'a Journal,
    from: u64,
    to: u64,
    /// Every change has a mark.
    all: bool,
    events: Vec<String>,
    spans: Vec<Span>,
}

/// The part from `from` to `to` (ns since the beginning). None: the whole session.
pub fn of(journal: &Journal, part: Option<(u64, u64)>) -> String {
    let (from, to) = part.unwrap_or((0, u64::MAX));
    let mut t = Trace { j: journal, from, to, all: part.is_some(), events: Vec::new(), spans: Vec::new() };
    t.curves();
    t.frames();
    t.waits();
    t.ways();
    t.burst();
    t.dots();
    t.said();
    t.lanes();
    for (group, name) in GROUPS.iter().enumerate() {
        t.events.push(format!(r#"{{"ph":"M","pid":{},"name":"process_name","args":{{"name":{}}}}}"#, group + 1, text(name)));
        t.events.push(format!(r#"{{"ph":"M","pid":{},"name":"process_sort_index","args":{{"sort_index":{group}}}}}"#, group + 1));
    }
    format!("{{\"displayTimeUnit\":\"ms\",\"traceEvents\":[\n{}\n]}}\n", t.events.join(",\n"))
}

/// A part as people say it, `18:31:46 18:32:00` or in seconds since the beginning, in nanoseconds since the beginning.
pub fn part(journal: &Journal, from: &str, to: &str) -> Result<(u64, u64), String> {
    let first: Vec<u64> = clock(&journal.head, 0).split(':').filter_map(|n| n.parse().ok()).collect();
    let at = |said: &str| {
        let wrong = || format!("{said}: neither a time as 18:31:46 nor seconds since the beginning");
        if !said.contains(':') {
            return said.parse::<f64>().ok().filter(|s| s.is_finite() && *s >= 0.0).map(|s| (s * 1e9) as u64).ok_or_else(wrong);
        }
        let all: Vec<u64> = said.split(':').map(str::parse).collect::<Result<_, _>>().map_err(|_| wrong())?;
        let of_day = |of: &[u64]| of.iter().fold(0, |sum, n| sum * 60 + n);
        // (A session may go on over midnight. What is told by the clock is whole seconds, and the session began within one.)
        let since = (of_day(&all) + 86_400).checked_sub(of_day(&first)).filter(|_| all.len() == 3 && all[0] < 24 && all[1] < 60 && all[2] < 60).ok_or_else(wrong)?;
        Ok((since % 86_400 * SECOND).saturating_sub(journal.head.began % 1000 * MS))
    };
    let (from, to) = (at(from)?, at(to)?);
    if from < to { Ok((from, to)) } else { Err("the end does not come after the beginning".into()) }
}

impl<'a> Trace<'a> {
    fn is_in(&self, from: u64, to: u64) -> bool {
        from <= self.to && to >= self.from
    }

    fn records(&self, name: &str) -> Vec<&'a Record> {
        let journal = self.j;
        let kind = journal.kinds.iter().position(|k| k.name == name);
        journal.records.iter().filter(|r| Some(r.kind) == kind).collect()
    }

    fn field(&self, r: &Record, name: &str) -> Option<f64> {
        self.j.number(r, self.j.kinds[r.kind].fields.iter().position(|f| f.0 == name)?)
    }

    /// A field that is a time.
    fn lasted(&self, r: &Record, name: &str) -> u64 {
        self.field(r, name).map_or(0, |n| n as u64)
    }

    /// A field as people read it: with its unit, or by its name.
    fn reads(&self, r: &Record, at: usize) -> Option<String> {
        let n = self.j.number(r, at)?;
        let unit = &self.j.kinds[r.kind].fields[at].1;
        let names = self.j.head.lists.iter().find(|l| l.0 == *unit);
        Some(names.and_then(|l| l.1.get(n as usize)).cloned().unwrap_or_else(|| amount(n, unit)))
    }

    fn named(&self, r: &Record, field: &str) -> Option<String> {
        self.reads(r, self.j.kinds[r.kind].fields.iter().position(|f| f.0 == field)?)
    }

    /// All of a record that was known.
    fn whole(&self, r: &Record) -> Said {
        let fields = self.j.kinds[r.kind].fields.iter().enumerate();
        fields.filter_map(|(at, f)| Some((f.0.replace('_', " "), self.reads(r, at)?))).chain([("frame".into(), r.frame.to_string())]).collect()
    }

    fn curve(&mut self, name: &str, at: u64, values: &[(&str, f64)]) {
        let values: Vec<_> = values.iter().filter(|v| v.1.is_finite()).map(|(what, n)| format!("{}:{n:.2}", text(what))).collect();
        if !values.is_empty() && self.is_in(at, at) {
            self.events.push(format!(r#"{{"ph":"C","pid":{},"ts":{},"name":{},"args":{{{}}}}}"#, CURVES + 1, time(at), text(name), values.join(",")));
        }
    }

    fn curves(&mut self) {
        for r in self.records("Frames") {
            let (Some(frames), Some(took)) = (self.field(r, "frames"), self.field(r, "time").filter(|t| *t > 0.0)) else { continue };
            self.curve("frames a second", r.time, &[("without generated ones", frames * 1e9 / took)]);
        }
        for (name, kind, fields, one) in LINES {
            for r in self.records(kind) {
                let values: Vec<_> = fields.iter().filter_map(|field| Some((*field, self.field(r, field)? / one))).collect();
                self.curve(name, r.time, &values);
            }
        }
    }

    fn frames(&mut self) {
        let mut began = BTreeMap::new();
        let held = self.records("HeldUp");
        for r in self.records("LongFrame") {
            let (shown, took) = (self.lasted(r, "shown"), self.lasted(r, "took"));
            let from = r.time.saturating_sub(took);
            began.insert(shown, from);
            let mut args = self.whole(r);
            for h in held.iter().filter(|h| self.lasted(h, "shown") == shown) {
                let [what, longest, together, times] = ["what", "longest", "together", "times"].map(|field| self.named(h, field).unwrap_or_else(|| "?".into()));
                args.push((what, format!("{longest} the longest, {together} together, {times} times")));
            }
            self.spans.push(Span { group: FRAMES, line: "long frames".into(), from, to: r.time, name: format!("{:.0} ms", took as f64 / 1e6), args, parts: vec![] });
        }
        // (What the threads did is written a while after the frame is over, but says which frame it was.)
        for r in self.records("LookedAt") {
            let (shown, took) = (self.lasted(r, "shown"), self.lasted(r, "took"));
            let from = *began.entry(shown).or_insert(r.time.saturating_sub(took));
            let name = format!("looked at {} times", self.lasted(r, "looks"));
            self.spans.push(Span { group: FRAMES, line: "frames looked at".into(), from, to: from + took, name, args: self.whole(r), parts: vec![] });
        }
        let journal = self.j;
        let said: BTreeMap<&str, &str> = journal.later.iter().map(|(_, what, said)| (&**what, &**said)).collect();
        for r in self.records("ThreadLook") {
            let Some(&frame) = began.get(&self.lasted(r, "shown")) else { continue };
            let [thread, stack, first, last] = ["thread", "stack", "first", "last"].map(|field| self.lasted(r, field));
            let mut args = self.whole(r);
            args.extend(said.get(&*format!("stack {stack}")).map(|at| ("stood at".into(), (*at).to_owned())));
            args.extend(said.get(&*format!("thread {thread}")).map(|is| ("is".into(), (*is).to_owned())));
            let line = format!("{} ({thread})", self.named(r, "role").unwrap_or_default());
            let name = self.named(r, "standing").unwrap_or_default();
            // (Seen once it was there for a moment, nobody knows for how long.)
            self.spans.push(Span { group: THREADS, line, from: frame + first, to: frame + last.max(first + MS), name, args, parts: vec![] });
        }
    }

    fn waits(&mut self) {
        for r in self.records("DriveStop") {
            let from = r.time.saturating_sub(self.lasted(r, "took"));
            self.spans.push(Span { group: SSD, line: "finished nothing".into(), from, to: r.time, name: "SSD finished nothing".into(), args: self.whole(r), parts: vec![] });
        }
        for r in self.records("SlowRead") {
            let parts = vec![("waits for a thread", self.lasted(r, "waited")), ("at the SSD", self.lasted(r, "disk")), ("unpacks", self.lasted(r, "rest"))];
            let from = r.time.saturating_sub(parts.iter().map(|p| p.1).sum());
            self.spans.push(Span { group: SSD, line: "slow reads".into(), from, to: r.time, name: "slow read".into(), args: self.whole(r), parts });
        }
        for r in self.records("ProgramWait") {
            let (from, name) = (r.time.saturating_sub(self.lasted(r, "took")), format!("waits: {}", self.named(r, "source").unwrap_or_default()));
            self.spans.push(Span { group: PROGRAMS, line: "a draw waits for its program".into(), from, to: r.time, name, args: self.whole(r), parts: vec![] });
        }
    }

    fn ways(&mut self) {
        for r in self.records("TextureWay") {
            let names = ["asked for", "queued", "waits for a thread", "is read", "goes to the card"];
            let parts: Vec<_> = names.into_iter().zip(["asked", "queued", "waited", "read", "card"].map(|field| self.lasted(r, field))).collect();
            let all = parts.iter().map(|p| p.1).sum();
            if all >= LONG_WAYS[usize::from(self.all)] && self.field(r, "bytes") > Some(0.0) {
                let name = format!("texture {}", self.lasted(r, "texture"));
                self.spans.push(Span { group: WAYS, line: "textures".into(), from: r.time.saturating_sub(all), to: r.time, name, args: self.whole(r), parts });
            }
        }
    }

    /// Everything the card was given in a burst, and when it did it. (Only of a part: it is as much as all the rest.)
    fn burst(&mut self) {
        if !self.all {
            return;
        }
        for r in self.records("ReadDone") {
            let parts = vec![("waits for a thread", self.lasted(r, "waited")), ("at the SSD", self.lasted(r, "disk")), ("unpacks", self.lasted(r, "rest"))];
            let from = r.time.saturating_sub(parts.iter().map(|p| p.1).sum());
            self.spans.push(Span { group: SSD, line: "every read of a burst".into(), from, to: r.time, name: "read".into(), args: self.whole(r), parts });
        }
        let journal = self.j;
        let [passes, by, into] = ["pass", "drawn by", "drawn into"].map(|sort| names(journal, sort));
        for r in self.records("CardStretch") {
            let [list, queue, pass, from, lasted] = ["list", "queue", "pass", "began", "lasted"].map(|field| self.lasted(r, field));
            let name = passes.get(&pass).copied().unwrap_or("?");
            let args = vec![("is".into(), name.to_owned()), ("for".into(), purpose(name).to_owned()), ("list".into(), list.to_string())];
            let line = if queue == 0 { "the queue that draws".into() } else { format!("queue {queue} beside it") };
            self.spans.push(Span { group: CARD, line, from, to: from + lasted, name: short(name), args, parts: vec![] });
        }
        let given: Vec<_> = self.records("Drawn").into_iter().filter(|r| self.is_in(r.time, r.time)).collect();
        let mut threads: Vec<u64> = given.iter().map(|r| self.lasted(r, "thread")).collect();
        threads.sort_unstable();
        threads.dedup();
        for (line, thread) in threads.iter().enumerate() {
            self.line(GIVEN, line + 1, &format!("thread {thread}"));
        }
        for r in given {
            let line = threads.binary_search(&self.lasted(r, "thread")).unwrap_or(0) + 1;
            let mut args = self.whole(r);
            let of = |names: &std::collections::HashMap<u64, &str>, field| names.get(&self.lasted(r, field)).map(|name| (*name).to_owned());
            let program = of(&by, "program").unwrap_or_else(|| "?".into());
            args.extend(of(&into, "into").map(|name| ("draws into".into(), name)));
            let name = short(&program);
            args.push(("programs".into(), program));
            self.dot(GIVEN, line, r.time, &name, &args);
        }
    }

    fn dot(&mut self, group: usize, line: usize, at: u64, name: &str, said: &Said) {
        let (group, line, name, args) = (group + 1, line + AFTER, text(name), args(said));
        self.events.push(format!(r#"{{"ph":"i","s":"t","pid":{group},"tid":{line},"ts":{},"name":{name},"args":{{{args}}}}}"#, time(at)));
    }

    fn line(&mut self, group: usize, line: usize, name: &str) {
        let (group, line) = (group + 1, line + AFTER);
        self.events.push(format!(r#"{{"ph":"M","pid":{group},"tid":{line},"name":"thread_name","args":{{"name":{}}}}}"#, text(name)));
        self.events.push(format!(r#"{{"ph":"M","pid":{group},"tid":{line},"name":"thread_sort_index","args":{{"sort_index":{line}}}}}"#));
    }

    fn dots(&mut self) {
        for (line, (kind, size)) in DOTS.into_iter().enumerate() {
            let records: Vec<_> = self.records(kind).into_iter().filter(|r| self.is_in(r.time, r.time)).collect();
            if records.is_empty() {
                continue;
            }
            let least = if size == "missing" { LARGE_BYTES } else { LARGE };
            let some = !self.all && !size.is_empty();
            self.line(CHANGES, line + 1, &if some { format!("{kind}, from {} on", if size == "missing" { "4 MiB".into() } else { format!("{LARGE:.0} pixels") }) } else { kind.into() });
            let mut each = BTreeMap::new();
            for r in records {
                *each.entry(r.time / SECOND).or_insert(0u32) += 1;
                if some && self.field(r, size).is_none_or(|n| n < least) {
                    continue;
                }
                let ways = [self.named(r, "became"), self.named(r, "from").zip(self.named(r, "to")).map(|(from, to)| format!("{from} to {to}")), self.named(r, "why")];
                let name = ways.into_iter().flatten().next().unwrap_or_else(|| kind.into());
                let whole = self.whole(r);
                self.dot(CHANGES, line + 1, r.time, &name, &whole);
            }
            if !size.is_empty() {
                // (Also when there was none: else the curve stays where it was.)
                let quiet: Vec<_> = each.keys().map(|s| s + 1).filter(|s| !each.contains_key(s)).collect();
                each.extend(quiet.into_iter().map(|s| (s, 0)));
                for (second, n) in each {
                    self.curve(&format!("{kind}, each second"), (second * SECOND).max(self.from), &[("all", n.into())]);
                }
            }
        }
    }

    fn said(&mut self) {
        self.line(SAID, 1, "facts");
        let journal = self.j;
        for (at, what, said) in &journal.later {
            // (Those are told of where they matter.)
            if self.is_in(*at, *at) && !crate::summary::NAMES.iter().any(|of| what.starts_with(of)) {
                self.dot(SAID, 1, *at, &format!("{what}: {said}"), &vec![(what.clone(), said.clone())]);
            }
        }
        self.line(SAID, 2, "time of day");
        let (from, end) = (self.from, journal.lasted().min(self.to));
        for at in (from.div_ceil(10 * SECOND)..=end / (10 * SECOND)).map(|n| n * 10 * SECOND) {
            self.dot(SAID, 2, at, &clock(&journal.head, at), &Vec::new());
        }
    }

    /// Puts what lasted on its lines, each beside those that go on meanwhile.
    fn lanes(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        spans.retain(|s| self.is_in(s.from, s.to));
        spans.sort_by(|a, b| (a.group, &a.line, a.from, b.to).cmp(&(b.group, &b.line, b.from, a.to)));
        let (mut number, mut before, mut ends) = (0, None, Vec::<u64>::new());
        for s in spans {
            let line = Some((s.group, s.line.clone()));
            if before != line {
                number += ends.len();
                (before, ends) = (line, Vec::new());
            }
            // (One frame is written down a moment after the next has begun: that is no two at once.)
            let little = if s.parts.is_empty() { MS.min((s.to - s.from) / 2) } else { 0 };
            let lane = ends.iter().position(|end| *end <= s.from + little).unwrap_or(ends.len());
            if lane == ends.len() {
                ends.push(0);
                self.line(s.group, number + lane + 1, &s.line);
            }
            let begins = s.from.max(ends[lane]);
            ends[lane] = s.to;
            let at = (s.group + 1, number + lane + 1);
            self.span(at, begins, s.to, &s.name, &args(&s.args));
            let mut from = s.from;
            for (name, took) in s.parts.into_iter().filter(|p| p.1 > 0) {
                self.span(at, from, from + took, name, "");
                from += took;
            }
        }
    }

    fn span(&mut self, (group, line): (usize, usize), from: u64, to: u64, name: &str, args: &str) {
        let (line, from, long, name) = (line + AFTER, time(from), time(to - from), text(name));
        self.events.push(format!(r#"{{"ph":"X","pid":{group},"tid":{line},"ts":{from},"dur":{long},"name":{name},"args":{{{args}}}}}"#));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::raw;
    use crate::kinds::{DriveStop, HeldUp, LongFrame, LookedAt, SlowRead, ThreadLook, TreeChange};
    use crate::summary::tests::session;

    const S: u64 = SECOND;

    fn tree(size: f64) -> TreeChange {
        TreeChange { tree: 1, view: 0, from: 1, to: 2, distance: 10.0, border: 9.0, faded: 0, missed: 0, new_rule: 0, size, speed: 1.0, model: 5 }
    }

    fn some() -> Journal {
        session(
            &[
                raw(20 * S, 1, &LongFrame { shown: 7, took: 400 * MS, usual: 50 * MS, unexplained: 300 * MS }),
                raw(20 * S + 200 * MS, 2, &LongFrame { shown: 8, took: 200 * MS + 9000, usual: 50 * MS, unexplained: 0 }),
                raw(20 * S, 1, &HeldUp { shown: 7, what: 1, longest: 5 * MS, together: 9 * MS, times: 3 }),
                raw(20 * S + 50 * MS, 1, &LookedAt { shown: 7, long: 1, took: 390 * MS, first: 60 * MS, looks: 9, programs: 0, ready: 0, hard_faults: 0, cost: MS, asking: 0, meeting: 0, looking: 0 }),
                raw(20 * S + 50 * MS, 1, &ThreadLook { shown: 7, thread: 12, role: 1, standing: 2, reason: 0, stack: 3, looks: 4, first: 60 * MS, last: 200 * MS, worked: 0 }),
                raw(20 * S, 1, &DriveStop { took: 390 * MS, waiting: 3, answered: MS, temperature: 40.0 }),
                raw(21 * S, 1, &SlowRead { urgency: 0, file: 1, stored: 1, unpacked: 1, waited: 100 * MS, disk: 20 * MS, rest: 0 }),
                raw(21 * S + 50 * MS, 1, &SlowRead { urgency: 0, file: 1, stored: 1, unpacked: 1, waited: 100 * MS, disk: 20 * MS, rest: 0 }),
                raw(30 * S, 1, &tree(200.0)),
                raw(31 * S, 1, &tree(20.0)),
            ],
            true,
        )
    }

    /// Brackets, quotation marks and commas as they must be, without a reader for it.
    fn is_whole(json: &str) -> bool {
        let (mut open, mut quoted, mut escaped, mut last) = (Vec::new(), false, false, ' ');
        for c in json.chars() {
            if quoted {
                quoted = escaped || c != '"';
                escaped = c == '\\' && !escaped;
                continue;
            }
            match c {
                '"' => quoted = true,
                '{' | '[' => open.push(c),
                '}' | ']' if last == ',' || open.pop() != Some(if c == '}' { '{' } else { '[' }) => return false,
                ',' if [',', '{', '['].contains(&last) => return false,
                _ => {}
            }
            if !c.is_whitespace() {
                last = c;
            }
        }
        open.is_empty() && !quoted && !json.contains("NaN") && !json.contains("inf")
    }

    #[test]
    fn a_burst_has_each_draw_but_only_in_a_part() {
        let journal = crate::summary::burst::tests::some();
        let text = of(&journal, Some((99 * S, 103 * S)));
        assert!(is_whole(&text), "{text}");
        for said in [
            r#""ts":101000000.000,"dur":6000.000,"name":"draws MS_Tree PS_Tree to 1488x832:f10:Target""#,
            r#""for":"choosing what has to be drawn""#,
            r#""name":"thread 41""#,
            r#""draws into":"1488x832:f10:Target""#,
            r#""name":"every read of a burst""#,
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!of(&journal, None).contains("MS_Tree"));
    }

    #[test]
    fn what_lay_beside_what() {
        let text = of(&some(), None);
        assert!(is_whole(&text), "{text}");
        for said in [
            // The frame, and the thread from the frame's beginning on, though it was written later.
            r#""ts":19600000.000,"dur":400000.000,"name":"400 ms""#,
            r#""textures":"5.0 ms the longest, 9.0 ms together, 3 times""#,
            r#""ts":19660000.000,"dur":140000.000"#,
            r#""ts":19610000.000,"dur":390000.000,"name":"SSD finished nothing""#,
            // A read and its parts.
            r#""ts":20880000.000,"dur":120000.000,"name":"slow read""#,
            r#""ts":20980000.000,"dur":20000.000,"name":"at the SSD""#,
            r#""name":"frames a second","args":{"without generated ones":20.00}"#,
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        // Two frames one after the other lie in one, though written down a moment late; two reads at once lie in two lanes.
        assert_eq!(text.matches(r#""args":{"name":"long frames"}"#).count(), 1);
        assert_eq!(text.matches(r#""args":{"name":"slow reads"}"#).count(), 2);
        // Of a whole session only the large changes have a mark, but all are counted.
        assert_eq!(text.matches(r#""name":"detail 1 to detail 2""#).count() + text.matches(r#""name":"1 to 2""#).count(), 1);
        assert_eq!(text.matches(r#""name":"TreeChange, each second","args":{"all":1.00}"#).count(), 2);
    }

    #[test]
    fn a_part_has_all_of_its_changes_and_nothing_else() {
        let journal = some();
        let text = of(&journal, Some((30 * S, 32 * S)));
        assert!(is_whole(&text), "{text}");
        assert_eq!(text.matches(r#""name":"1 to 2""#).count(), 2);
        assert!(!text.contains("400 ms") && !text.contains("slow read\""), "{text}");
    }

    #[test]
    fn a_part_is_told_by_the_clock_or_in_seconds() {
        let journal = some();
        let [from, to] = [20, 25].map(|s| clock(&journal.head, s * S));
        assert_eq!(part(&journal, &from, &to), Ok((20 * S, 25 * S)));
        assert_eq!(part(&journal, "1.5", "2"), Ok((1500 * MS, 2 * S)));
        assert!([("5", "4"), ("x", "4"), ("18:61:00", "18:62:00"), ("18:20", "18:30")].iter().all(|(a, b)| part(&journal, a, b).is_err()));
    }

    #[test]
    fn a_text_with_everything_in_it_stays_one() {
        assert_eq!(text("a \"b\" \\ c\n"), r#""a \"b\" \\ c\u000a""#);
        assert!(is_whole(&text("a \"b\" \\ c\n")));
    }
}
