//! What a journal says, in plain words: how fast it ran, which frames were long and why, what filled the card, and what could not be measured.
//!
//! Kinds with no part of their own here are listed with the first and the last of each of their numbers, so a new one is seen without any work on this.
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::file::{Head, Journal, Row};
use crate::pops::{self, FEW};

/// A frame that took so long is one to look into, in nanoseconds.
const LONG: f64 = 100e6;
/// So many of the longest are told one by one.
const TOLD: usize = 15;
/// What facts begin with that only give a number its name: threads, stacks, files, parts of a frame, programs of draws, and what they draw into.
pub(crate) const NAMES: [&str; 7] = ["thread ", "stack ", "file ", "pass ", "drawn by ", "drawn into ", "made by "];
/// A frame that ends so soon after a mark may have been held up by its picture, in nanoseconds.
const PICTURED: u64 = 1_000_000_000;
const MIB: f64 = (1 << 20) as f64;

/// Year, month, day, hour, minute, second of a time in milliseconds since 1970, with local time so many minutes ahead.
fn date(ms: u64, ahead: i64) -> [i64; 6] {
    let s = (ms / 1000) as i64 + ahead * 60;
    let (days, s) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // (Howard Hinnant's `civil_from_days`: years that begin in March.)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day = z.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    [year + era * 400 + i64::from(month <= 2), month, of_year - (153 * m + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60]
}

/// Local time of day at so many nanoseconds of a journal.
pub(crate) fn clock(of: &Head, time: u64) -> String {
    let [.., h, m, s] = date(of.began + time / 1_000_000, of.ahead);
    format!("{h:02}:{m:02}:{s:02}")
}

/// For a file's name.
pub(crate) fn stamp(ms: u64, ahead: i64) -> String {
    let [y, m, d, h, min, s] = date(ms, ahead);
    format!("{y:04}-{m:02}-{d:02}-{h:02}{min:02}{s:02}")
}

/// Writes the summary of a journal beside it, as text.
pub fn beside(path: &Path) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let journal = Journal::read(std::io::BufReader::new(file))?;
    // (With its mark, so that every editor on Windows takes it for what it is.)
    std::fs::write(path.with_extension("txt"), format!("\u{feff}{}", of(&journal).replace('\n', "\r\n"))).map_err(|e| e.to_string())
}

pub fn of(journal: &Journal) -> String {
    said(journal).text
}

/// What led up to a mark, so many seconds of it and the two after it, in plain words; and from when until when that is (ns).
pub fn marked(journal: &Journal, mark: u64, before: f64) -> Result<(String, u64, u64), String> {
    const AFTER: u64 = 2_000_000_000;
    let found = journal.rows("Mark", ["mark"]).into_iter().find(|r| r.is[0] == Some(mark as f64)).ok_or_else(|| format!("there is no mark {mark}"))?;
    // (A burst that followed it is part of it, with all that was told of the card then: that comes a few seconds later.)
    let burst = burst::bursts(journal).into_iter().find(|b| b.mark == mark as f64).map_or(0, |b| {
        let card = journal.rows("CardStretch", ["began"]);
        card.iter().filter(|r| r.time < b.to + 10 * AFTER && r.is[0] < Some(b.to as f64)).map(|r| r.time).fold(b.to, u64::max)
    });
    let (from, to) = (found.time.saturating_sub((before.max(0.0) * 1e9) as u64), burst.max(found.time + AFTER));
    let said = |time| clock(&journal.head, time);
    let text = format!("Mark {mark} at {}: what follows is about {} to {} only.\n\n{}{}", said(found.time), said(from), said(to), ways::late(journal, found.time), of(&journal.stretch(from, to)));
    Ok((text, from, to))
}

/// The numbers of the summary, for a comparison.
pub(crate) struct Numbers {
    pub kept: Vec<Kept>,
    pub seen: BTreeMap<&'static str, HashSet<u64>>,
    pub minutes_in_world: f64,
}

pub(crate) fn numbers(journal: &Journal) -> Numbers {
    let s = said(journal);
    Numbers { kept: s.kept, seen: s.seen, minutes_in_world: s.minutes_in_world }
}

fn said(journal: &Journal) -> Summary<'_> {
    let mut s = Summary { j: journal, text: String::new(), told: Vec::new(), missing: Vec::new(), kept: Vec::new(), seen: BTreeMap::new(), minutes_in_world: 0.0 };
    s.minutes_in_world = sum(&s.played(), 1) / 60e9;
    s.head();
    s.in_the_way();
    s.marks();
    s.speed();
    s.long_frames();
    s.leaps();
    s.drive();
    s.looked_at();
    s.processor();
    s.trees();
    s.cars_and_people();
    s.cars();
    s.lamps();
    s.sun();
    s.textures();
    s.ways();
    s.card();
    s.memory();
    s.passes();
    s.bursts();
    s.lab();
    s.watched();
    s.near();
    s.minutes();
    s.areas();
    s.rest();
    s.itself();
    s.not_measured();
    s
}

struct Summary<'a> {
    j: &'a Journal,
    text: String,
    /// Kinds that have had their say.
    told: Vec<&'static str>,
    /// What nobody could measure.
    missing: Vec<String>,
    /// The numbers that were said, and things with a name that lasts.
    kept: Vec<Kept>,
    seen: BTreeMap<&'static str, HashSet<u64>>,
    minutes_in_world: f64,
}

macro_rules! says {
    ($s:expr, $($text:tt)*) => { let _ = writeln!($s.text, $($text)*); };
}

pub(crate) mod burst;
mod drive;
mod cars;
mod kept;
mod leaps;
mod memory;
mod near;
mod passes;
mod threads;
mod watched;
mod ways;
mod world;

pub(crate) use kept::{Kept, Part, Witness};
pub use burst::short;
pub(crate) use passes::purpose;

impl Summary<'_> {
    fn title(&mut self, title: &str) {
        says!(self, "\n{title}\n{}", "-".repeat(title.chars().count()));
    }

    fn rows<const N: usize>(&mut self, name: &'static str, fields: [&str; N]) -> Vec<Row<N>> {
        self.told.push(name);
        self.j.rows(name, fields)
    }

    /// Local time of day at so many nanoseconds.
    fn clock(&self, time: u64) -> String {
        clock(&self.j.head, time)
    }

    fn head(&mut self) {
        let (head, lasted) = (&self.j.head, self.j.lasted());
        let [y, m, d, ..] = date(head.began, head.ahead);
        let areas: Vec<_> = head.areas.iter().filter(|a| a.2 > 0).map(|a| &*a.1).collect();
        let mut text = format!(
            "Tequila journal of {y:04}-{m:02}-{d:02}, {} to {} ({:.1} minutes; times are local)\nlevel {}, {}, about: {}\n",
            self.clock(0),
            self.clock(lasted),
            lasted as f64 / 60e9,
            head.level,
            head.every,
            areas.join(", ")
        );
        for (what, said) in &head.facts {
            let _ = writeln!(text, "{what}: {said}");
        }
        match self.j.end {
            None => text += "The game or the PC stopped before the journal could be closed: its last moments may be missing.\n",
            Some(end) if end.dropped > 0 => {
                let _ = writeln!(text, "{} records were dropped for want of room, of {}.", end.dropped, end.dropped + end.written);
            }
            _ => {}
        }
        if self.j.cut {
            text += "The end of the file is damaged and was left out.\n";
        }
        if self.j.skipped > 0 {
            let _ = writeln!(text, "{} records are of kinds this file does not describe.", self.j.skipped);
        }
        self.text += &text;
        // (Those are told of where they matter.)
        let names = |what: &str| NAMES.iter().any(|of| what.starts_with(of));
        let later: Vec<_> = self.j.later.iter().filter(|(_, what, _)| !names(what)).collect();
        if !later.is_empty() {
            self.title("What changed meanwhile");
            for (time, what, said) in later {
                says!(self, "{}  {what}: {said}", self.clock(*time));
            }
        }
    }

    /// The moments the player marked.
    fn marks(&mut self) {
        let rows = self.rows("Mark", ["mark", "pictured"]);
        if rows.is_empty() {
            return;
        }
        self.title("Moments marked with the key");
        for r in &rows {
            let Some(mark) = r.is[0] else { continue };
            let picture = if r.is[1] > Some(0.0) { format!(", with the picture ..mark-{mark:.0}.png") } else { String::new() };
            says!(self, "  {}  mark {mark:.0}{picture}", self.clock(r.time));
        }
        says!(self, "More of one, with what led up to it: tequila-journal <this file.tqj> mark <its number>");
    }

    /// Records of frames in the world: when, how many frames, their time, the longest. Without those of a burst, which slows them, unless there are no others.
    fn played(&self) -> Vec<Row<4>> {
        let all = self.j.rows("Frames", ["frames", "time", "longest", "in_the_world"]).into_iter().filter(|r| r.is[3] == Some(1.0) && r.is[0] > Some(0.0));
        let bursts = burst::disturbed(self.j);
        let (slowed, own): (Vec<_>, Vec<_>) = all.partition(|r| bursts.iter().any(|b| r.time > b.0 && r.time.saturating_sub(r.is[1].unwrap_or(0.0) as u64) < b.1));
        if own.is_empty() { slowed } else { own }
    }

    fn speed(&mut self) {
        let slow = self.rows("Frames", ["slow_hundredth", "with_generated", "in_the_world"]);
        let played = self.played();
        self.title("Speed");
        if played.is_empty() {
            says!(self, "No frame of the world was recorded.");
            return;
        }
        says!(self, "{:.1} frames a second on average over {:.1} minutes in the world (without generated ones).", rate(&played), sum(&played, 1) / 60e9);
        self.state(Part::Can, "minutes in the world", sum(&played, 1) / 60e9, "min");
        self.state(Part::Frames, "frames a second on average", rate(&played), "fps");
        self.state(Part::Frames, "the longest frame", played.iter().filter_map(|r| r.is[2]).fold(0.0, f64::max) / 1e6, "ms");
        let mut slow: Vec<f64> = slow.iter().filter(|r| r.is[2] == Some(1.0)).filter_map(|r| r.is[0]).filter(|&t| t > 0.0).collect();
        slow.sort_by(f64::total_cmp);
        if let (Some(middle), Some(worst)) = (slow.get(slow.len() / 2), slow.last()) {
            self.state(Part::Frames, "the slowest hundredth, usually", 1e9 / middle, "fps");
            self.state(Part::Frames, "the slowest hundredth, in the worst minute", 1e9 / worst, "fps");
            says!(self, "The slowest hundredth of a minute's frames: usually {:.1} fps, in the worst minute {:.1}. (F9's 1% low leaves loading out and can be higher.)", 1e9 / middle, 1e9 / worst);
        }
        // The same by how full the card was.
        let memory = self.j.rows("CardMemory", ["used", "budget"]);
        let mut parts: [Vec<Row<4>>; 3] = Default::default();
        for r in &played {
            let last = memory[..memory.partition_point(|m| m.time <= r.time)].last();
            if let Some(&[Some(used), Some(budget)]) = last.map(|m| &m.is).filter(|is| is[1] > Some(0.0)) {
                parts[if used >= budget { 2 } else { usize::from(used >= 0.92 * budget) }].push(*r);
            }
        }
        for (part, said) in parts.iter().zip(["less than 92 % full", "92 to 100 % full", "over what Windows gives"]) {
            if !part.is_empty() {
                says!(self, "  with the card's memory {said}: {:.1} fps ({:.1} minutes)", rate(part), sum(part, 1) / 60e9);
            }
        }
    }

    fn long_frames(&mut self) {
        let long = self.rows("LongFrame", ["shown", "took", "usual", "unexplained"]);
        let held = self.rows("HeldUp", ["shown", "what", "longest", "together", "times"]);
        self.title("Long frames");
        let names = self.j.head.lists.iter().find(|l| l.0 == "held").map(|l| l.1.clone()).unwrap_or_default();
        let name = |n: f64| names.get(n as usize).cloned().unwrap_or_else(|| format!("kind {n}"));
        struct Told {
            time: u64,
            took: f64,
            usual: f64,
            unexplained: f64,
            /// For how much of it the drive with the game's files finished nothing.
            stood: f64,
            held: Vec<(f64, String)>,
        }
        let (stops, _) = self.stops();
        let mut all: Vec<Told> = Vec::new();
        for r in &long {
            let [Some(shown), Some(took), Some(usual), Some(unexplained)] = r.is else { continue };
            // (They come right behind their frame.)
            let from = held.partition_point(|h| h.time < r.time);
            let own = held[from..].iter().take_while(|h| h.is[0] == Some(shown));
            let mut held: Vec<_> = own.filter_map(|h| Some((h.is[3]?.max(h.is[2]?), name(h.is[1]?)))).collect();
            held.sort_by(|a, b| b.0.total_cmp(&a.0));
            all.push(Told { time: r.time, took, usual, unexplained, stood: Self::stood(&stops, r.time, took), held });
        }
        let over: Vec<_> = all.iter().filter(|l| l.took >= LONG).collect();
        says!(self, "{} frames took half as long again as usual, or longer; {} of them over {:.0} ms.", all.len(), over.len(), LONG / 1e6);
        // What each is put down to: the drive, if it stood for half of what the frame lost, for other waits are then for the same reason. Else the longest
        // wait, if that is more than what is left without it.
        let mut causes: Vec<(String, usize, f64)> = Vec::new();
        let marks: Vec<u64> = self.j.rows("Mark", ["pictured"]).iter().filter(|r| r.is[0] > Some(0.0)).map(|r| r.time).collect();
        // (Its picture is asked for after the press, so a frame that was long before that is not its doing. Half of what it lost may be.)
        let pictured = |l: &Told| marks.iter().any(|&mark| l.time >= mark && l.time - mark < PICTURED && (l.time - mark) as f64 >= (l.took - l.usual) / 2.0);
        let bursts = burst::disturbed(self.j);
        for l in &over {
            let held = l.held.first().filter(|h| h.0 > l.unexplained).map_or("unexplained", |h| &*h.1);
            let cause = if pictured(l) {
                "the picture of a mark, which the journal took"
            } else if bursts.iter().any(|b| l.time > b.0 && l.time.saturating_sub(l.took as u64) < b.1) {
                "a burst, in which the journal wrote everything down"
            } else if l.stood > 0.0 && l.stood >= (l.took - l.usual) / 2.0 {
                "the SSD, which finished nothing meanwhile"
            } else {
                held
            };
            match causes.iter_mut().find(|c| c.0 == cause) {
                Some(c) => (c.1, c.2) = (c.1 + 1, c.2 + l.took - l.usual),
                None => causes.push((cause.to_owned(), 1, l.took - l.usual)),
            }
        }
        causes.sort_by_key(|c| std::cmp::Reverse(c.1));
        self.events(Part::Long, "frames half as long again as usual, or longer", all.len() as f64, Witness::Has("Frames"));
        self.events(Part::Long, "of them over 100 ms", over.len() as f64, Witness::Has("Frames"));
        for (cause, n, lost) in &causes {
            self.events(Part::Long, format!("over 100 ms, mostly {cause}"), *n as f64, Witness::Has("Frames"));
            let each = lost / 1e6 / self.minutes_in_world.max(1e-9);
            self.one_of(Part::Long, format!("lost to {cause}"), each, "ms a minute", Witness::Has("Frames"));
        }
        for (cause, n, lost) in &causes {
            says!(self, "  {n:4}  mostly {cause} ({:.0} ms lost in all)", lost / 1e6);
        }
        let mut worst: Vec<&Told> = over.clone();
        worst.sort_by(|a, b| b.took.total_cmp(&a.took));
        if !worst.is_empty() {
            says!(self, "The longest:");
        }
        for l in worst.iter().take(TOLD) {
            let held: Vec<_> = l.held.iter().take(3).map(|h| format!("{} {:.0} ms", h.1, h.0 / 1e6)).collect();
            let held = if held.is_empty() { "nothing was noted".into() } else { held.join(", ") };
            let stood = if l.stood > 0.0 { format!("; the SSD finished nothing for {:.0} ms of it", l.stood / 1e6) } else { String::new() };
            says!(self, "  {}  {:.0} ms (usual {:.0}): {held}; unexplained {:.0} ms{stood}", self.clock(l.time), l.took / 1e6, l.usual / 1e6, l.unexplained / 1e6);
        }
    }

    /// The names a file has for the numbers of a unit.
    fn name(&self, unit: &str, n: f64) -> String {
        let all = self.j.head.lists.iter().find(|l| l.0 == unit);
        all.and_then(|l| l.1.get(n as usize)).cloned().unwrap_or_else(|| format!("{unit} {n}"))
    }

    /// Trees that changed in sight, and what kind of a pop each was.
    fn trees(&mut self) {
        if self.changes("tree", "Trees", "Trees", "TreeChange") {
            self.missing.push("trees: the change to the far model of a whole group, trees the game draws one by one, lamps' shadows and reflections, and whether something stands before a tree".into());
            self.missing.push("trees: whether the upscaler or generated frames let a fade look like a jump".into());
        }
        if self.changes("object", "Objects", "ObjectLooks", "ObjectChange") {
            self.missing.push("objects: those drawn in groups (grass, for one), one that takes another's place (the far model of a house), lamps' shadows and reflections, and whether something stands before them".into());
        }
    }

    /// The changes of one sort of thing, which has a kind for its totals and one for each change. Whether there is anything of it.
    fn changes(&mut self, what: &str, title: &str, totals: &'static str, each: &'static str) -> bool {
        let given = self.rows(totals, ["view", "looks", &format!("{what}s"), "in_sight", "out_of_sight", "unread"]);
        let rows = self.rows(each, [what, "view", "from", "to", "distance", "border", "faded", "missed", "new_rule", "size", "speed"]);
        if given.is_empty() && rows.is_empty() {
            return false;
        }
        self.title(&format!("{title} that changed in sight"));
        let mut last: Vec<Row<6>> = Vec::new();
        for r in given {
            match last.iter_mut().find(|l| l.is[0] == r.is[0]) {
                Some(l) => *l = r,
                None => last.push(r),
            }
        }
        for r in &last {
            let [Some(view), Some(looks), Some(all), Some(seen), Some(unseen), Some(unread)] = r.is else { continue };
            if looks == 0.0 {
                self.missing.push(format!("{what}s: none could be looked at ({unread:.0} tries; the log says why)"));
                continue;
            }
            if view > 1.0 {
                says!(self, "In {}: {:.0} {what}s each frame. Their changes are not followed yet.", self.name("view", view), all / looks);
                continue;
            }
            let unread = if unread > 0.0 { format!("; {unread:.0} times something could not be read") } else { String::new() };
            says!(self, "In {}: {:.0} {what}s each frame, {seen:.0} changes in sight, {unseen:.0} out of it or too small to see{unread}.", self.name("view", view), all / looks);
        }
        let mut all: Vec<_> = rows.iter().filter_map(|r| {
            let [Some(tree), Some(view), Some(from), Some(to), Some(distance), border, Some(faded), Some(missed), new, Some(size), Some(speed)] = r.is else { return None };
            let (itself, shadow) = (view == 0.0, view == 1.0 || view == 2.0);
            Some((pops::Change { time: r.time, thing: tree as u64, itself, shadow, from: from as u64, to: to as u64, distance, border: border.unwrap_or(f64::NAN), speed, faded, missed, new_rule: new > Some(0.0) }, size))
        }).collect();
        all.sort_by_key(|c| c.0.time);
        let kinds = pops::kinds(&all.iter().map(|c| c.0).collect::<Vec<_>>());
        let own: Vec<_> = all.iter().zip(&kinds).filter(|(c, _)| c.0.itself).collect();
        self.events(Part::PopIn, format!("{what}s: changes in sight"), own.len() as f64, Witness::Has(totals));
        for kind in pops::Kind::ALL {
            let n = own.iter().filter(|c| *c.1 == kind).count();
            self.events(Part::PopIn, format!("{what}s {}", kind.says()), n as f64, Witness::Has(totals));
        }
        let popped = if what == "tree" { "trees that changed not by the rules" } else { "objects that changed not by the rules" };
        for (c, _) in own.iter().filter(|c| *c.1 != pops::Kind::ByTheRules) {
            self.seen(popped, c.0.thing);
        }
        if !own.is_empty() {
            says!(self, "{} changes of {what}s themselves, by their kind:", own.len());
        }
        for kind in pops::Kind::ALL {
            let n = own.iter().filter(|c| *c.1 == kind).count();
            if n > 0 {
                says!(self, "  {n:6}  {:3.0} %  {}", 100.0 * n as f64 / own.len() as f64, kind.says());
            }
        }
        let beside = |kind| kinds.iter().filter(|k| **k == kind).count();
        let (alone, with) = (beside(pops::Kind::ShadowOnly), beside(pops::Kind::WithIt));
        if alone + with > 0 {
            says!(self, "Shadows and reflections of {what}s: {alone} changed alone, {with} within a second of their {what}.");
        }
        let mut ways: Vec<(u64, u64)> = own.iter().map(|(c, _)| (c.0.from, c.0.to)).collect();
        ways.sort_unstable();
        ways.dedup();
        if !ways.is_empty() {
            says!(self, "From what to what, with the middle one of each number (away in m, the game's border in m, frames of the fade, height on the screen in pixels):");
        }
        for (from, to) in ways {
            let these: Vec<_> = own.iter().filter(|(c, _)| (c.0.from, c.0.to) == (from, to)).map(|(c, _)| *c).collect();
            let of = |field: fn(&(pops::Change, f64)) -> f64| middle(these.iter().map(|&c| field(c)).collect());
            let (away, border, frames, size) = (of(|c| c.0.distance), of(|c| c.0.border), of(|c| c.0.faded), of(|c| c.1));
            let way = format!("{} to {}", self.name("detail", from as f64), self.name("detail", to as f64));
            says!(self, "  {:6}  {way:<32} {away:6.0} {:>6} {frames:6.0} {size:6.0}", these.len(), metres(border));
        }
        let mut worst: Vec<_> = own.iter().filter(|c| *c.1 != pops::Kind::ByTheRules).collect();
        worst.sort_by(|a, b| b.0.1.total_cmp(&a.0.1));
        if !worst.is_empty() {
            says!(self, "The largest on the screen that were not faded by the rules:");
        }
        for ((c, size), kind) in worst.iter().take(TOLD) {
            let way = format!("{} to {}", self.name("detail", c.from as f64), self.name("detail", c.to as f64));
            says!(self, "  {}  {size:4.0} pixels, {:.0} m away (border {}), {way}: {}", self.clock(c.time), c.distance, metres(c.border), kind.says());
        }
        true
    }

    /// The shadows of lamps: which had one, and which came and went before the player's eyes.
    fn lamps(&mut self) {
        let totals = self.rows("LampShadows", ["looks", "lamps", "wanting", "picked", "quarter", "half", "full", "double", "room", "without", "in_sight", "out_of_sight"]);
        let rows = self.rows("LampShadow", ["lamp", "from", "to", "distance", "reach", "faded", "with_the_lamp", "size"]);
        let Some(last) = totals.last() else { return };
        let [looks, lamps, wanting, picked, quarter, half, full, double, room, without, seen, unseen] = last.is.map(|n| n.unwrap_or(0.0));
        self.title("Shadows of lamps");
        if looks == 0.0 {
            return;
        }
        let each = |n: f64| n / looks;
        says!(self, "Each frame, on average: {:.1} lamps, {:.1} of them want a shadow, {:.1} have one (at most {room:.0} can).", each(lamps), each(wanting), each(picked));
        says!(self, "Of those: {:.1} in double size, {:.1} in full, {:.1} in half, {:.1} in a quarter.", each(double), each(full), each(half), each(quarter));
        says!(self, "Wanted one, lit something in the picture and had none: {:.1} each frame.", each(without));
        says!(self, "{seen:.0} changes in sight, {unseen:.0} out of it.");
        for (name, n) in [("lamps", lamps), ("lamps that want a shadow", wanting), ("lamps that have one", picked), ("lamps lit in the picture that wanted one and had none", without)] {
            self.state(Part::PopIn, format!("{name}, each frame"), each(n), "count");
        }
        struct One {
            time: u64,
            lamp: f64,
            way: (u64, u64),
            distance: f64,
            faded: f64,
            with_it: bool,
            size: f64,
        }
        let all: Vec<_> = rows.iter().filter_map(|r| {
            let [Some(lamp), Some(from), Some(to), Some(distance), _, Some(faded), Some(with_it), Some(size)] = r.is else { return None };
            Some(One { time: r.time, lamp, way: (from as u64, to as u64), distance, faded, with_it: with_it > 0.0, size })
        }).collect();
        if all.is_empty() {
            return;
        }
        let (own, with): (Vec<_>, Vec<_>) = all.iter().partition(|one| !one.with_it);
        let kinds: [(&str, fn(&One) -> bool); 5] = [
            ("got a shadow that faded in", |one| one.way.0 == 0 && one.faded >= FEW),
            ("got a shadow all at once", |one| one.way.0 == 0 && one.faded < FEW),
            ("lost their shadow, faded out", |one| one.way.1 == 0 && one.faded >= FEW),
            ("lost their shadow all at once", |one| one.way.1 == 0 && one.faded < FEW),
            ("got one of another size", |one| one.way.0 != 0 && one.way.1 != 0),
        ];
        says!(self, "{} times a lamp came or went itself, with its shadow. The others, lamps that stayed:", with.len());
        for (said, is) in kinds {
            let n = own.iter().filter(|one| is(one)).count();
            if n > 0 {
                self.events(Part::PopIn, format!("lamps that stayed {said}"), n as f64, Witness::Has("LampShadows"));
                says!(self, "  {n:6}  {:3.0} %  {said}", 100.0 * n as f64 / own.len() as f64);
            }
        }
        // One that goes and is back within a second, or the other way round.
        let mut last: std::collections::HashMap<u64, u64> = std::collections::HashMap::new();
        let mut back = 0;
        for one in own.iter().filter(|one| one.way.0 == 0 || one.way.1 == 0) {
            let before = last.insert(one.lamp.to_bits(), one.time);
            back += u64::from(before.is_some_and(|before| one.time - before < 1_000_000_000));
        }
        if back > 0 {
            says!(self, "{back} of them within a second of the same lamp's last one: that flickers.");
        }
        self.events(Part::PopIn, "lamps' shadows back within a second", f64::from(back as u32), Witness::Has("LampShadows"));
        let mut ways: Vec<_> = own.iter().map(|one| one.way).collect();
        ways.sort_unstable();
        ways.dedup();
        if !ways.is_empty() {
            says!(self, "From what size to what, with the middle one of each number (away in m, frames of the fade, height of what the lamp lights on the screen in pixels):");
        }
        for way in ways {
            let these: Vec<_> = own.iter().filter(|one| one.way == way).collect();
            let of = |field: fn(&One) -> f64| middle(these.iter().map(|one| field(one)).collect());
            let said = format!("{} to {}", self.name("shadow", way.0 as f64), self.name("shadow", way.1 as f64));
            says!(self, "  {:6}  {said:<20} {:6.0} {:6.0} {:6.0}", these.len(), of(|one| one.distance), of(|one| one.faded), of(|one| one.size));
        }
        let mut worst: Vec<_> = own.iter().filter(|one| one.faded < FEW).collect();
        worst.sort_by(|a, b| b.size.total_cmp(&a.size));
        if !worst.is_empty() {
            says!(self, "The largest on the screen without a fade to speak of:");
        }
        for one in worst.iter().take(TOLD) {
            let said = format!("{} to {}", self.name("shadow", one.way.0 as f64), self.name("shadow", one.way.1 as f64));
            says!(self, "  {}  {said}, {:.0} m away", self.clock(one.time), one.distance);
        }
    }

    /// Textures coarser than the game wanted them: how many, what for, and which the longest.
    fn textures(&mut self) {
        let rows = self.rows("Textures", ["wanted", "for_budget", "waiting", "on_their_way", "missing_for_budget", "missing_waiting", "groups", "groups_held_back"]);
        let queue = self.rows("TextureQueue", ["asked", "first_ones", "entries", "pages", "busy", "added", "over_budget", "full"]);
        let changes = self.rows("TextureChange", ["texture", "from", "to", "wanted", "loaded", "levels", "width", "height", "missing", "lasted"]);
        let since = self.played().first().map_or(0, |r| r.time);
        let all: Vec<_> = rows.iter().filter(|r| r.time >= since).collect();
        let Some(last) = all.last() else { return };
        self.title("Textures coarser than the game wanted them");
        let mean = |at: usize| all.iter().filter_map(|r| r.is[at]).sum::<f64>() / all.len() as f64;
        says!(self, "Wanted at a time: {:.0} textures on average, in {:.0} groups.", mean(0), mean(6));
        self.state(Part::Textures, "textures wanted at a time", mean(0), "count");
        let ways = [("held back by the budget", vec![1], 4), ("not there yet", vec![2, 3], 5)];
        for (said, counts, missing) in &ways {
            let number = |r: &Row<8>| counts.iter().filter_map(|&at| r.is[at]).sum::<f64>();
            let usual = all.iter().map(|r| number(r)).sum::<f64>() / all.len() as f64;
            let Some(worst) = all.iter().max_by(|a, b| a.is[*missing].unwrap_or(0.0).total_cmp(&b.is[*missing].unwrap_or(0.0))) else { continue };
            self.state(Part::Textures, format!("{said}, textures at a time"), usual, "count");
            self.state(Part::Textures, format!("{said}, short on average"), mean(*missing) / MIB, "MiB");
            self.state(Part::Textures, format!("{said}, short at the worst"), worst.is[*missing].unwrap_or(0.0) / MIB, "MiB");
            says!(
                self,
                "  {said}: {usual:.0} on average, {:.0} MiB short; at the worst {:.0} MiB at {}, for {:.0} textures",
                mean(*missing) / MIB,
                worst.is[*missing].unwrap_or(0.0) / MIB,
                self.clock(worst.time),
                number(worst)
            );
        }
        if let Some([asked, first_ones, entries, pages, busy, added, over_budget, full]) = grown(&queue, since) {
            says!(self, "Looked at for the queue {asked:.0} times, queued {added:.0} times. Not queued, by the engine's reasons:");
            for (n, said) in [
                (first_ones, "too many new textures at once"),
                (entries, "too many textures at once"),
                (pages, "too much memory at once"),
                (busy, "the texture was still being changed"),
                (over_budget, "no memory left in the budget"),
                (full, "the queue was full"),
            ] {
                if n > 0.0 {
                    says!(self, "  {n:8.0}  {said}");
                }
            }
        }
        // How long each was coarser than wanted, and most of all what for. (What is still open counts to the last look.)
        struct One {
            texture: f64,
            began: u64,
            budget: f64,
            late: f64,
            /// Width and height when all is there, and the coarsest it was seen at: levels wanted, loaded, of how many.
            size: [f64; 2],
            levels: [f64; 3],
        }
        let mut done: Vec<One> = Vec::new();
        let mut open: std::collections::HashMap<u64, (One, u64, f64)> = std::collections::HashMap::new();
        let short = |state: f64| (1.0..=3.0).contains(&state);
        let add = |one: &mut One, state: f64, time: f64| if state == 1.0 { one.budget += time } else { one.late += time };
        for r in changes.iter() {
            let [Some(texture), Some(_), Some(to), Some(wanted), Some(loaded), Some(levels), Some(width), Some(height), ..] = r.is else { continue };
            let known = open.remove(&texture.to_bits());
            let mut one = match known {
                Some((mut one, then, state)) => {
                    add(&mut one, state, (r.time - then) as f64);
                    one
                }
                None if short(to) => One { texture, began: r.time, budget: 0.0, late: 0.0, size: [width, height], levels: [wanted, loaded, levels] },
                None => continue,
            };
            if short(to) {
                if wanted - loaded > one.levels[0] - one.levels[1] {
                    one.levels = [wanted, loaded, levels];
                }
                open.insert(texture.to_bits(), (one, r.time, to));
            } else {
                done.push(one);
            }
        }
        for (_, (mut one, then, state)) in open {
            add(&mut one, state, last.time.saturating_sub(then) as f64);
            done.push(one);
        }
        done.retain(|one| one.began >= since);
        if done.is_empty() {
            return;
        }
        let count = |least: f64| done.iter().filter(|one| one.budget + one.late >= least * 1e9).count();
        says!(self, "{} times a texture was coarser than wanted when it was looked at, {} of them for 3 s or more, {} for 10 s or more.", done.len(), count(3.0), count(10.0));
        done.sort_by(|a, b| (b.budget + b.late).total_cmp(&(a.budget + a.late)).then(a.texture.total_cmp(&b.texture)));
        for (name, least) in [("a texture coarser than wanted", 0.0), ("of them for 3 s or more", 3.0), ("of them for 10 s or more", 10.0)] {
            let n = done.iter().filter(|one| one.budget + one.late >= least * 1e9).count();
            self.events(Part::Textures, name, n as f64, Witness::Has("Textures"));
        }
        for one in done.iter().filter(|one| one.budget + one.late >= 3e9) {
            self.seen("textures coarser than wanted for 3 s or more", one.texture as u64);
        }
        says!(self, "The longest (a texture has a number that is the same in every session):");
        for one in done.iter().take(TOLD) {
            let [wanted, loaded, levels] = one.levels;
            let at = |n: f64| one.size.map(|side| (side / (levels - n).max(0.0).exp2()).max(1.0));
            let size = |n: f64| if n > 0.0 { format!("{:.0}x{:.0}", at(n)[0], at(n)[1]) } else { "nothing".into() };
            let why = if one.budget > one.late { "for want of budget" } else { "not there yet" };
            says!(self, "  {}  texture {:.0}: {:.0} s {why}, wanted {}, had {}", self.clock(one.began), one.texture, (one.budget + one.late) / 1e9, size(wanted), size(loaded));
        }
        self.missing.push("textures: whether a coarse one was in the picture, and those the engine makes itself or loads whole with something else".into());
    }

    /// The sun's shadows: how far they reach, and how coarse they are.
    fn sun(&mut self) {
        let rows = self.rows("SunShadows", ["looks", "map", "half_wanted", "jumps", "end_1", "end_2", "end_3", "end_4", "pixel_1", "pixel_2", "pixel_3", "pixel_4"]);
        let jumps = self.rows("SunJump", ["zone", "from", "to", "pixel_from", "pixel_to", "map_from", "map_to"]);
        let since = self.played().first().map_or(0, |r| r.time);
        let Some(last) = rows.last() else { return };
        self.title("Shadows of the sun");
        let [looks, _, small, all, ..] = last.is.map(|n| n.unwrap_or(0.0));
        let mut maps: Vec<f64> = rows.iter().filter(|r| r.time >= since).filter_map(|r| r.is[1]).filter(|&n| n > 0.0).collect();
        maps.sort_by(f64::total_cmp);
        maps.dedup();
        if !maps.is_empty() {
            says!(self, "Their map is {} pixels wide.", maps.iter().map(|n| format!("{n:.0}")).collect::<Vec<_>>().join(" or "));
        }
        for zone in 0..4 {
            let (Some([least, end, most]), pixel) = (spread(&rows, 4 + zone, since), spread(&rows, 8 + zone, since)) else { continue };
            self.state(Part::PopIn, format!("the sun's shadow zone {} reaches to", zone + 1), end, "m");
            if let Some([_, usual, _]) = pixel {
                self.state(Part::PopIn, format!("a pixel of zone {} covers", zone + 1), usual * 100.0, "cm");
            }
            let pixel = pixel.map_or("not known".into(), |[least, usual, most]| format!("{:.1} cm ({:.1} to {:.1})", usual * 100.0, least * 100.0, most * 100.0));
            says!(self, "  zone {}: to {end:.0} m on average ({least:.0} to {most:.0}); a pixel of the map covers {pixel}", zone + 1);
        }
        if small > 0.0 {
            says!(self, "In {small:.0} frames the game wanted the map of half the size, and Tequila kept the large one. (The zones were laid out in {looks:.0}; at night not in all.)");
        }
        // (A zone that is another one in frame after frame is on its way: that is told once, from where to where.)
        const ON_ITS_WAY: u64 = 500_000_000;
        let mut ways: Vec<(Row<7>, u64, usize)> = Vec::new();
        for r in jumps.iter().filter(|r| r.time >= since) {
            match ways.iter_mut().rev().find(|way| way.0.is[0] == r.is[0]).filter(|way| r.time - way.1 < ON_ITS_WAY) {
                Some((first, last, steps)) => {
                    [2, 4, 6].into_iter().for_each(|i| first.is[i] = r.is[i]);
                    (*last, *steps) = (r.time, *steps + 1);
                }
                None => ways.push((*r, r.time, 1)),
            }
        }
        says!(self, "In {all:.0} frames something in this was quite another number than in the frame before. Since the world was there, by zone:");
        for (r, last, steps) in ways.iter().take(TOLD) {
            let [Some(zone), from, to, pixel_from, pixel_to, Some(map_from), Some(map_to)] = r.is else { continue };
            let end = |n: Option<f64>| n.map_or("none".into(), |n| format!("{n:.1} m"));
            let pixel = |n: Option<f64>| n.map_or("none".into(), |n| format!("{:.2} cm", n * 100.0));
            let how = if *steps == 1 { "at once".into() } else { format!("in {steps} steps over {:.1} s", (last - r.time) as f64 / 1e9) };
            says!(self, "  {}  zone {zone:.0} {how}: end {} to {}, a pixel {} to {}, map {map_from:.0} to {map_to:.0}", self.clock(r.time), end(from), end(to), pixel(pixel_from), pixel(pixel_to));
        }
        if ways.len() > TOLD {
            says!(self, "  and {} more", ways.len() - TOLD);
        }
    }

    fn card(&mut self) {
        let memory = self.rows("CardMemory", ["used", "budget", "beside", "moved_out"]);
        let since = self.played().first().map_or(0, |r| r.time);
        // (From the last one before the first frame of the world.)
        let until = self.played().last().map_or(u64::MAX, |r| r.time);
        let world = &memory[memory.partition_point(|r| r.time <= since).saturating_sub(1)..memory.partition_point(|r| r.time <= until)];
        self.title("The card's memory");
        let (Some(first), Some(last)) = (world.first(), world.last()) else {
            says!(self, "Nothing was recorded.");
            return;
        };
        let mib = |n: Option<f64>| n.map_or("?".into(), |n| format!("{:.0}", n / MIB));
        let most = world.iter().filter_map(|r| r.is[0]).fold(0.0, f64::max);
        says!(self, "In use: {} MiB when the world was there, {} at the end, {:.0} at the most; Windows gives {}.", mib(first.is[0]), mib(last.is[0]), most / MIB, mib(last.is[1]));
        self.state(Part::Card, "the most in use", most / MIB, "MiB");
        self.state(Part::Card, "usually in use", middle(world.iter().filter_map(|r| r.is[0]).collect()) / MIB, "MiB");
        self.state(Part::Card, "Windows gives", last.is[1].unwrap_or(f64::NAN) / MIB, "MiB");
        let beside = middle(world.iter().filter_map(|r| r.is[2]).collect());
        self.state(Part::Card, "usually in the PC's memory beside it", beside / MIB, "MiB");
        says!(self, "In the PC's memory beside it: {} MiB, then {}.", mib(first.is[2]), mib(last.is[2]));
        let moved = world.iter().filter_map(|r| Some((r.is[3]?, r.time))).fold((0.0, 0), |most, r| if r.0 > most.0 { r } else { most });
        self.state(Part::Card, "the most Windows moved out", moved.0 / MIB, "MiB");
        if moved.0 > 0.0 {
            says!(self, "Moved out of the card by Windows: {:.0} MiB at the most, at {}; {} MiB at the end.", moved.0 / MIB, self.clock(moved.1), mib(last.is[3]));
        } else {
            says!(self, "Windows moved nothing out of the card.");
        }
        let over = world.iter().filter(|r| r.is[0] > r.is[1]).count();
        self.state(Part::Card, "of the time over what Windows gives", 100.0 * over as f64 / world.len() as f64, "%");
        if over > 0 {
            says!(self, "It was over what Windows gives in {:.0} % of the records.", 100.0 * over as f64 / world.len() as f64);
        }
        self.pools(since);
        let made = self.rows("OwnTextures", ["made", "released", "rested", "failed"]);
        if let Some([made, released, rested, failed]) = grown(&made, since) {
            self.events(Part::Targets, "made", made, Witness::Has("OwnTextures"));
            self.events(Part::Targets, "given up", released, Witness::Has("OwnTextures"));
            self.events(Part::Targets, "got no memory", failed, Witness::Has("OwnTextures"));
            says!(self, "The engine's own textures since the world was there: {made:.0} made, {released:.0} given up, {rested:.0} given back because they were idle, {failed:.0} got no memory.");
        }
    }

    /// What of the card's memory grew since the world's second minute, and did not come back. (In the first it still fills up. The middle one of a
    /// minute's records, for a single one may be of a moment with a menu open, or of the game's end.)
    fn pools(&mut self, since: u64) {
        let pools = self.rows("CardPools", ["files", "free", "targets", "buffers", "rays"]);
        let used = self.j.rows("CardMemory", ["used"]);
        const MINUTE: u64 = 60_000_000_000;
        let Some(end) = self.played().last().map(|r| r.time) else { return };
        if end < since + MINUTE * 5 / 2 {
            return;
        }
        // (The last is what is left of what Windows says when the others are taken away.)
        let names = ["textures of the game's files", "free in their heaps", "textures the engine draws into", "buffers", "structures for rays", "the rest: driver, upscaler, window"];
        let parts = |r: &Row<5>| {
            let all = r.is.map(|n| n.unwrap_or(0.0));
            let used = used[..used.partition_point(|u| u.time <= r.time)].last().and_then(|u| u.is[0]);
            let rest = used.map_or(0.0, |used| used - all.iter().sum::<f64>());
            [all[0], all[1], all[2], all[3], all[4], rest]
        };
        let middle = |from: u64, to: u64| {
            let own: Vec<_> = pools.iter().filter(|r| (from..to).contains(&r.time)).map(parts).collect();
            (!own.is_empty()).then(|| {
                std::array::from_fn::<f64, 6, _>(|i| {
                    let mut all: Vec<f64> = own.iter().map(|parts| parts[i]).collect();
                    all.sort_by(f64::total_cmp);
                    all[all.len() / 2]
                })
            })
        };
        let (from, to) = (since + MINUTE, end - MINUTE);
        let (Some(first), Some(last)) = (middle(from, from + MINUTE), middle(to, end)) else { return };
        let mut lines: Vec<_> = names.into_iter().zip(first).zip(last).map(|((name, a), b)| (name, a, b)).collect();
        lines.sort_by(|a, b| (b.2 - b.1).total_cmp(&(a.2 - a.1)));
        says!(self, "What is in it, in MiB: the usual in the minute from {}, in the last minute, from {}, and the difference:", self.clock(from), self.clock(to));
        for (name, a, b) in lines {
            self.state(Part::Card, format!("{name}, in the last minute"), b / MIB, "MiB");
            self.state(Part::Card, format!("{name}, grown since the second minute"), (b - a) / MIB, "MiB");
            says!(self, "  {name:<34} {:>6.0} {:>6.0} {:>+6.0}", a / MIB, b / MIB, (b - a) / MIB);
        }
    }

    /// A few lines about each of the others.
    fn areas(&mut self) {
        let since = self.played().first().map_or(0, |r| r.time);
        let mut lines = Vec::new();
        let sizes = self.rows("PictureSize", ["width", "height", "drawn_width", "drawn_height", "generated"]);
        if let Some(&Row { is: [Some(w), Some(h), dw, dh, generated], .. }) = sizes.last() {
            let drawn = dw.zip(dh).map_or("by the engine's own upscaler".into(), |(w, h)| format!("{w:.0}x{h:.0}"));
            lines.push(format!("Picture: {w:.0}x{h:.0}, drawn {drawn}, {:.0} generated wanted for each.", generated.unwrap_or(0.0)));
        }
        let rows = self.rows("FileTextures", ["finer", "coarser", "came_to_nothing", "shown", "way", "longest_way"]);
        if let Some([finer, coarser, nothing, shown, way, _]) = grown(&rows, since) {
            let longest = rows.last().and_then(|r| r.is[5]).unwrap_or(0.0);
            let each = way / 1e6 / shown.max(1.0);
            self.events(Part::Textures, "made finer", finer, Witness::Has("FileTextures"));
            self.events(Part::Textures, "made coarser", coarser, Witness::Has("FileTextures"));
            self.state(Part::Textures, "from first bytes to shown", each, "ms");
            lines.push(format!("Textures: {finer:.0} times finer, {coarser:.0} coarser, {nothing:.0} changes came to nothing. Shown {each:.1} ms after their first bytes, {:.0} at the most.", longest / 1e6));
        }
        lines.extend(self.went_without(since));
        let rows = self.rows("CardWork", ["busy", "warm"]);
        if let Some([_, busy, _]) = spread(&rows, 0, since) {
            let warm = spread(&rows, 1, since).map_or("its temperature is not known".into(), |[least, _, most]| format!("{least:.0} to {most:.0} °C"));
            lines.push(format!("Card: busy {busy:.0} % of a frame on average, {warm}."));
            self.state(Part::Card, "busy with Tequila's lists, of a frame", busy, "%");
            if let Some([_, usual, _]) = spread(&rows, 1, since) {
                self.state(Part::Card, "temperature", usual, "°C");
            }
        }
        let rows = self.rows("ProcessorWork", ["game", "all"]);
        if let (Some([_, game, _]), Some([_, all, most])) = (spread(&rows, 0, since), spread(&rows, 1, since)) {
            lines.push(format!("Processor: {game:.0} % with the game and {all:.0} % with everything on average, {most:.0} % at the most."));
            self.state(Part::Frames, "processor busy with the game", game, "%");
            self.state(Part::Can, "processor busy with everything", all, "%");
        }
        lines.extend(self.parts(since));
        let rows = self.rows("Ram", ["game", "free"]);
        if let (Some([_, _, game]), Some([least, usual, _])) = (spread(&rows, 0, since), spread(&rows, 1, since)) {
            lines.push(format!("The PC's memory: {:.0} MiB free on average, {:.0} at the least; the game had asked for {:.0} MiB at the most, with what Windows keeps on the SSD.", usual / MIB, least / MIB, game / MIB));
            self.state(Part::Can, "the PC's memory free", usual / MIB, "MiB");
            self.state(Part::Card, "the game's own memory in the PC, at the most", game / MIB, "MiB");
        }
        let rows = self.rows("Streamed", ["used", "budget", "refused"]);
        if let (Some([_, used, most]), Some(Row { is: [_, Some(budget), _], .. }), Some([.., refused])) = (spread(&rows, 0, since), rows.last(), grown(&rows, since)) {
            lines.push(format!("Streamed: {:.0} MiB on average, {:.0} at the most, of {:.0}; no room {refused:.0} times.", used / MIB, most / MIB, budget / MIB));
            self.state(Part::Card, "streamed memory", used / MIB, "MiB");
            self.events(Part::Card, "streamed memory had no room", refused, Witness::Has("Streamed"));
        }
        let rows = self.rows("Reads", ["files", "failed", "stored", "unpacked", "waited", "longest"]);
        if let Some([files, failed, stored, unpacked, waited, _]) = grown(&rows, since) {
            let longest = spread(&rows, 5, since).map_or(0.0, |[.., most]| most);
            let each = waited / 1e6 / files.max(1.0);
            self.events(Part::Ssd, "reads from the game's files", files, Witness::Has("Reads"));
            self.events(Part::Ssd, "reads that failed", failed, Witness::Has("Reads"));
            self.one_of(Part::Ssd, "MiB read from the game's files", stored / MIB / self.minutes_in_world, "a minute", Witness::Has("Reads"));
            self.state(Part::Ssd, "a read done after it was asked for", each, "ms");
            lines.push(format!(
                "Reads: {files:.0} from the game's files, {:.0} MiB there and {:.0} unpacked, {failed:.0} failed. Done {each:.1} ms after they were asked for, {:.0} at the most.",
                stored / MIB,
                unpacked / MIB,
                longest / 1e6
            ));
        }
        let rows = self.rows("Programs", ["compiled", "from_disk", "failed", "time", "left_out"]);
        if let Some([compiled, disk, failed, time, left_out]) = grown(&rows, since) {
            for (name, n) in [("programs compiled", compiled), ("programs taken from disk", disk), ("programs that failed", failed), ("draws left out for want of a program", left_out)] {
                self.events(Part::Shaders, name, n, Witness::Has("Programs"));
            }
            lines.push(format!("Programs for the card: {compiled:.0} compiled, {disk:.0} from disk, {failed:.0} failed, {:.1} s of their threads' time; {left_out:.0} draws left out for want of one.", time / 1e9));
        }
        let rows = self.rows("Objects", ["in_full", "places", "by_name", "places_by_name"]);
        if let (Some([_, usual, most]), Some(Row { is: [_, Some(places), ..], .. })) = (spread(&rows, 0, since), rows.last()) {
            lines.push(format!("The world's objects in full detail: {usual:.0} on average, {most:.0} at the most, of {places:.0} places."));
        }
        lines.extend(self.streets(since));
        let rows = self.rows("Place", ["x", "y", "z", "speed"]);
        let places: Vec<_> = rows.iter().filter(|r| r.time >= since).filter_map(|r| Some((r.time, [r.is[0]?, r.is[1]?, r.is[2]?]))).collect();
        if !places.is_empty() {
            let step = |w: &[(u64, [f64; 3])]| {
                let way = w[0].1.iter().zip(w[1].1).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
                (way / ((w[1].0 - w[0].0) as f64 / 1e9).max(1e-3) < leaps::LEAP).then_some(way)
            };
            let way = places.windows(2).filter_map(step).fold(0.0, |all, way| all + way) / 1000.0;
            lines.push(format!("The camera went {way:.1} km."));
            self.state(Part::Can, "the camera went", way, "km");
            self.one_of(Part::Can, "km in a minute in the world", way / self.minutes_in_world, "km", Witness::Has("Place"));
        }
        let rows = self.rows("Moment", ["hour", "minute", "in_a_menu", "loading"]);
        let own: Vec<_> = rows.iter().filter(|r| r.time >= since).collect();
        let time = |r: &Row<4>| r.is[0].zip(r.is[1]).map(|(h, m)| format!("{h:02.0}:{m:02.0}"));
        if let (Some(first), Some(last)) = (own.first(), own.last()) {
            let still = own.iter().filter(|r| r.is[2] > Some(0.0) || r.is[3] > Some(0.0)).count();
            self.state(Part::Can, "in a menu, on the map or loading", 100.0 * still as f64 / own.len() as f64, "%");
            self.state(Part::Can, "the game's hour at first", first.is[0].unwrap_or(f64::NAN), "h");
            let times = time(first).zip(time(last)).map_or("the game's own time is not known".into(), |(a, b)| format!("{a} at first by the game's own clock, {b} at the end"));
            lines.push(format!("{}{}; {:.0} % of the time in a menu, on the map or loading.", times[..1].to_uppercase(), &times[1..], 100.0 * still as f64 / own.len() as f64));
        }
        if !lines.is_empty() {
            self.title("The other areas, since the world was there");
            for line in lines {
                says!(self, "{line}");
            }
        }
    }

    /// A line for every minute, or for every few of a long session.
    fn minutes(&mut self) {
        let played = self.played();
        let (Some(first), Some(last)) = (played.first(), played.last()) else { return };
        const LINES: u64 = 40;
        let each = (last.time - first.time).div_ceil(60_000_000_000).div_ceil(LINES).max(1);
        self.title(&if each == 1 { "Minute by minute".to_owned() } else { format!("Every {each} minutes") });
        // (Memory in MiB.)
        let columns = [
            ("CardMemory", "used", "VRAM", MIB),
            ("CardPools", "targets", "targets", MIB),
            ("CardPools", "files", "textures", MIB),
            ("CardPools", "buffers", "buffers", MIB),
            ("Streamed", "used", "streamed", MIB),
            ("Ram", "free", "RAM free", MIB),
            ("CardWork", "busy", "card %", 1.0),
            ("CardWork", "warm", "card °C", 1.0),
        ];
        let columns: Vec<_> = columns.into_iter().map(|(kind, field, said, one)| (self.j.rows(kind, [field]), said, one)).filter(|c| c.0.iter().any(|r| r.is[0].is_some())).collect();
        let head: String = columns.iter().map(|c| format!("  {:>8}", c.1)).collect();
        says!(self, "from      fps   longest ms{head}");
        let (span, mut rest) = (each * 60_000_000_000, &played[..]);
        while let Some(begun) = rest.first() {
            let (own, more) = rest.split_at(rest.partition_point(|r| r.time < begun.time + span));
            let longest = own.iter().filter_map(|r| r.is[2]).fold(0.0, f64::max);
            let end = own.last().map_or(0, |r| r.time);
            let mut line = format!("{}  {:4.1}  {:10.0}", self.clock(begun.time), rate(own), longest / 1e6);
            for (rows, _, one) in &columns {
                let last = rows[..rows.partition_point(|r| r.time <= end)].last().and_then(|r| r.is[0]);
                let _ = write!(line, "  {:>8}", last.map_or("?".into(), |n| format!("{:.0}", n / one)));
            }
            says!(self, "{line}");
            rest = more;
        }
    }

    /// Every kind that nothing above is about, and of all kinds what nobody knew.
    fn rest(&mut self) {
        let mut text = String::new();
        for (at, kind) in self.j.kinds.iter().enumerate() {
            // (No long frame is good news, and nothing that is missing.)
            if ["Itself", "LongFrame", "HeldUp", "LookedAt", "ThreadLook", "ProgramLook", "SlowRead", "ProgramWait", "DriveStop", "ProgramFiles", "HistoryLost", "Mark", "WithoutRays", "ThingChange", "NotReflected", "MirrorChange", "Burst", "Drawn", "CardStretch", "ReadDone", "DrawAlone", "Lab", "CarDetail", "Eye", "BufferMade", "BufferGone", "TextureMade", "TextureIs", "BytesChange", "ByNumber", "RawSaved", "Watched", "WroteThere", "TakenAway", "MarkDone"].contains(&&*kind.name) {
                continue;
            }
            let told = self.told.iter().any(|told| *told == kind.name);
            let records: Vec<_> = self.j.records.iter().filter(|r| r.kind == at).collect();
            let (Some(first), Some(last)) = (records.first(), records.last()) else {
                let asked = self.j.head.areas.iter().any(|a| a.0 == kind.area && a.2 >= kind.level);
                if asked {
                    self.missing.push(format!("{} (no record)", kind.says));
                }
                continue;
            };
            if !told {
                let _ = writeln!(text, "{} ({} records)", kind.says, records.len());
            }
            for (i, (name, unit, _)) in kind.fields.iter().enumerate() {
                let name = name.replace('_', " ");
                let known: Vec<f64> = records.iter().filter_map(|r| self.j.number(r, i)).collect();
                if known.is_empty() {
                    self.missing.push(format!("{name}: {}", kind.says));
                    continue;
                }
                if told {
                    continue;
                }
                let said = |n: Option<f64>| n.map_or("?".into(), |n| amount(n, unit));
                let (a, b) = (said(self.j.number(first, i)), said(self.j.number(last, i)));
                if unit.starts_with("total") {
                    let _ = writeln!(text, "  {name}: {b}");
                } else {
                    let (least, most) = known.iter().fold((f64::MAX, f64::MIN), |(l, m), &n| (l.min(n), m.max(n)));
                    let _ = writeln!(text, "  {name}: first {a}, last {b}, between {} and {}", amount(least, unit), amount(most, unit));
                }
            }
        }
        if !text.is_empty() {
            self.title("Everything else");
            self.text += &text;
        }
    }

    fn itself(&mut self) {
        let rows = self.j.rows("Itself", ["written", "dropped", "bytes", "thread", "in_frames", "longest_in_a_frame", "memory"]);
        let frames: f64 = self.j.rows("Frames", ["frames"]).iter().filter_map(|r| r.is[0]).sum();
        let Some(Row { time, is: [Some(written), Some(dropped), Some(bytes), Some(thread), Some(inside), Some(longest), Some(memory)], .. }) = rows.last().copied() else {
            return;
        };
        self.title("What the journal cost");
        says!(
            self,
            "{written:.0} records, {dropped:.0} dropped, {:.1} MiB in the file, {:.1} MiB of memory.\nIts own thread worked {:.2} % of the time. In the game's threads: {:.4} ms a frame, {:.3} ms at the most (what single records take is not in it).",
            bytes / MIB,
            memory / MIB,
            100.0 * thread / (time as f64).max(1.0),
            inside / 1e6 / frames.max(1.0),
            longest / 1e6
        );
        let parts = self.own_work(&[]);
        if !parts.is_empty() {
            says!(self, "What its parts worked in the game's threads (of each second on average, in the worst stretch of a second or more, the longest at once):");
            for (part, usual, worst, at, longest) in parts {
                says!(self, "  {:8.2} ms {:8.2} ms at {} {:8.3} ms  {}", usual / 1e6, worst / 1e6, self.clock(at), longest / 1e6, self.name("part", part));
            }
        }
    }

    /// For each part of the journal: the time it worked in the game's threads, of each second in all and in the worst stretch, when that was, and the longest
    /// at once. The dearest first. A stretch that touches one of the times to leave out is not the worst.
    fn own_work(&mut self, leave_out: &[(u64, u64)]) -> Vec<(f64, f64, f64, u64, f64)> {
        let mut by_part: BTreeMap<u64, Vec<(u64, f64, f64)>> = BTreeMap::new();
        for row in self.rows("OwnWork", ["part", "time", "longest"]) {
            if let [Some(part), Some(time), Some(longest)] = row.is {
                by_part.entry(part as u64).or_default().push((row.time, time, longest));
            }
        }
        let each_second = |from: &(u64, f64, f64), to: &(u64, f64, f64)| (to.1 - from.1) / ((to.0 - from.0) as f64 / 1e9);
        let mut all = Vec::new();
        for (part, rows) in by_part {
            let (first, last) = (rows[0], rows[rows.len() - 1]);
            if last.0 == first.0 {
                continue;
            }
            let (mut from, mut worst) = (first, (0.0, first.0));
            for to in &rows {
                if to.0 - from.0 >= 900_000_000 {
                    let is = each_second(&from, to);
                    let left_out = leave_out.iter().any(|&(began, ended)| began <= to.0 && ended >= from.0);
                    worst = if is > worst.0 && !left_out { (is, from.0) } else { worst };
                    from = *to;
                }
            }
            all.push((part as f64, each_second(&first, &last), worst.0, worst.1, last.2));
        }
        all.sort_by(|a, b| b.2.total_cmp(&a.2));
        all
    }

    /// Whether the journal itself was in the way: more than a tenth of a second of each, in some part and stretch (all threads together). Said first,
    /// for then the numbers of speed are not only the game's. Not when the drive stood (a part that reads a file then stands as long as the game does) nor in
    /// a burst, which is meant to be heavy and says so.
    fn in_the_way(&mut self) {
        const MUCH: f64 = 100e6;
        let mut leave_out: Vec<_> = self.stops().0.iter().map(drive::Stop::times).collect();
        leave_out.extend(burst::disturbed(self.j));
        for (part, _, worst, at, _) in self.own_work(&leave_out) {
            if worst > MUCH {
                says!(
                    self,
                    "CAREFUL: the journal itself may have slowed the game. Its part \"{}\" worked {:.0} ms of a second in the game's threads at {}, so what is said of speed there may not be the game's own.",
                    self.name("part", part),
                    worst / 1e6,
                    self.clock(at)
                );
            }
        }
    }

    fn not_measured(&mut self) {
        let off: Vec<_> = self.j.head.areas.iter().filter(|a| a.2 == 0).map(|a| a.1.clone()).collect();
        if !off.is_empty() {
            self.missing.push(format!("not asked for: {}", off.join(", ")));
        }
        // (A place in the game that is not as the engine knows it.)
        let unfit = self.j.later.iter().filter(|(_, what, _)| what == "not available");
        self.missing.extend(unfit.map(|(_, _, why)| format!("not available: {why}")));
        if self.missing.is_empty() {
            return;
        }
        self.title("Not measured");
        for line in std::mem::take(&mut self.missing) {
            says!(self, "{line}");
        }
    }
}

fn sum(rows: &[Row<4>], at: usize) -> f64 {
    rows.iter().filter_map(|r| r.is[at]).sum()
}

/// The last row until then, or the first of all.
fn from<const N: usize>(rows: &[Row<N>], since: u64) -> Option<&Row<N>> {
    rows[..rows.partition_point(|r| r.time <= since)].last().or(rows.first())
}

/// By how much each field of what only grows has grown since then.
fn grown<const N: usize>(rows: &[Row<N>], since: u64) -> Option<[f64; N]> {
    let (first, last) = (from(rows, since)?, rows.last()?);
    Some(std::array::from_fn(|i| (last.is[i].unwrap_or(0.0) - first.is[i].unwrap_or(0.0)).max(0.0)))
}

/// The least, the mean and the most of a field since then.
fn spread<const N: usize>(rows: &[Row<N>], at: usize, since: u64) -> Option<[f64; 3]> {
    let known: Vec<f64> = rows.iter().filter(|r| r.time >= since).filter_map(|r| r.is[at]).collect();
    let (least, most) = known.iter().fold((f64::MAX, f64::MIN), |(l, m), &n| (l.min(n), m.max(n)));
    (!known.is_empty()).then(|| [least, known.iter().sum::<f64>() / known.len() as f64, most])
}

/// The middle one of some numbers, of those that are known.
fn middle(mut all: Vec<f64>) -> f64 {
    all.retain(|n| !n.is_nan());
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(f64::NAN)
}

/// A distance, or that there is none.
fn metres(n: f64) -> String {
    if n < 1e6 { format!("{n:.0}") } else { "?".into() }
}

/// Frames a second.
fn rate(rows: &[Row<4>]) -> f64 {
    sum(rows, 0) / (sum(rows, 1) / 1e9).max(1e-9)
}

/// A number with its unit, as people read it.
pub(crate) fn amount(n: f64, unit: &str) -> String {
    match unit {
        "bytes" | "total-bytes" => format!("{:.1} MiB", n / MIB),
        "ns" | "total-ns" => format!("{:.1} ms", n / 1e6),
        "count" | "total" | "number" | "held" | "view" | "detail" | "shadow" | "texture" | "answer" | "begins" | "maker" | "why" | "group" | "use" | "role" | "standing" | "program" | "source" | "slowed" | "thing" | "lost" | "generates" | "became" | "mirrored" | "work" | "part" => format!("{n:.0}"),
        "percent" => format!("{n:.0} %"),
        "celsius" => format!("{n:.0} °C"),
        _ => format!("{n:.1} {unit}"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::file::tests::{raw, written};
    use crate::kinds::{CardMemory, CardPools, CardWork, FileTextures, Frames, HeldUp, Itself, LampShadow, LampShadows, LongFrame, Mark, Moment, ObjectChange, ObjectLooks, OwnWork, PictureSize, Place, Reads, Streamed, SunJump, SunShadows, TextureChange, TextureQueue, Textures, TreeChange, Trees};
    use crate::{UNKNOWN, store::Raw};

    const S: u64 = 1_000_000_000;
    const MS: u64 = 1_000_000;

    pub(crate) fn session(more: &[Raw], end: bool) -> Journal {
        let bytes = written(|w| {
            // Ten seconds of loading, then three minutes of twenty frames a second while the card fills up.
            for s in 0..190u64 {
                let (world, frames) = (s >= 10, if s < 10 { 60 } else { 20 });
                let used = 6400 + s.saturating_sub(10) * 8;
                w.record(&raw(s * S, s, &CardMemory { used: used << 20, budget: 7616 << 20, beside: 2000 << 20, beside_budget: 1, moved_out: 0 }));
                w.record(&raw(
                    s * S + 1,
                    s,
                    &CardPools { files: 900 << 20, free: 0, targets: (1500 + s.saturating_sub(10) * 7) << 20, buffers: 2000 << 20, rays: 100 << 20 },
                ));
                w.record(&raw(
                    s * S + 1,
                    s,
                    &Frames { frames, time: S, longest: 60 * MS, slow_hundredth: 100 * MS, with_generated: UNKNOWN, frame: s, draws: s, in_the_world: world.into() },
                ));
            }
            more.iter().for_each(|raw| w.record(raw));
            for (s, time) in [(20, 0), (21, 2 * MS), (22, 302 * MS), (30, 310 * MS)] {
                w.record(&raw(s * S, 1, &OwnWork { part: 4, time, times: s, longest: MS / 2 }));
            }
            w.record(&raw(190 * S, 1, &Itself { written: 9, dropped: 0, bytes: 1 << 20, thread: S, in_frames: 41 * MS, longest_in_a_frame: MS, memory: 1 << 21 }));
            if end {
                w.end(190 * S, 0).unwrap();
            } else {
                w.flush().unwrap();
            }
        });
        Journal::read(&bytes[..]).unwrap()
    }

    #[test]
    fn a_session_in_plain_words() {
        let held = |shown, what, longest, together| HeldUp { shown, what, longest: longest * MS, together: together * MS, times: 2 };
        let more = [
            raw(200 * S, 1, &LongFrame { shown: 500, took: 400 * MS, usual: 50 * MS, unexplained: 340 * MS }),
            raw(200 * S, 1, &held(500, 1, 10, 0)),
            raw(201 * S, 1, &LongFrame { shown: 520, took: 150 * MS, usual: 50 * MS, unexplained: MS }),
            raw(201 * S, 1, &held(520, 1, 20, 0)),
            raw(201 * S, 1, &held(520, 0, 60, 99)),
            raw(202 * S, 1, &LongFrame { shown: 530, took: 80 * MS, usual: 50 * MS, unexplained: 30 * MS }),
        ];
        let text = of(&session(&more, true));
        for said in [
            "Tequila journal of 2025-12-30, 14:06:40 to",
            "level 1, 1 s, about: always, vram",
            "20.0 frames a second on average over 3.0 minutes in the world",
            "usually 10.0 fps, in the worst minute 10.0",
            "less than 92 % full: 20.0 fps (1.3 minutes)",
            "92 to 100 % full: 20.0 fps",
            "over what Windows gives: 20.0 fps",
            "3 frames took half as long again as usual, or longer; 2 of them over 100 ms.",
            "1  mostly unexplained (350 ms lost in all)",
            "1  mostly programs (100 ms lost in all)",
            "400 ms (usual 50): textures 10 ms; unexplained 340 ms",
            "150 ms (usual 50): programs 99 ms, textures 20 ms; unexplained 1 ms",
            "In use: 6400 MiB when the world was there, 7832 at the end, 7832 at the most; Windows gives 7616.",
            "Its own thread worked 0.53 % of the time",
            "CAREFUL: the journal itself may have slowed the game. Its part \"part 4\" worked 300 ms of a second in the game's threads at 14:07:01",
            "31.00 ms   300.00 ms at 14:07:01    0.500 ms  part 4",
            "not asked for: picture, card",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        // (From the world's second minute to the last there are 59 s, with 7 and 1 MiB each. What grew most is the first.)
        let grew: Vec<_> = text.lines().skip_while(|l| !l.starts_with("What is in it")).skip(1).take(6).map(|l| l.split_whitespace().last().unwrap_or("")).collect();
        assert_eq!(grew, ["+413", "+59", "+0", "+0", "+0", "+0"], "{text}");
        assert!(!text.contains("stopped before") && !text.contains("NaN"), "{text}");
        assert!(text.contains("Where the camera is, and how fast it moves (no record)"), "{text}");
        assert_eq!(text.lines().skip_while(|l| *l != "Minute by minute").count().min(6), 6);
    }

    #[test]
    fn a_mark_is_told_and_its_picture_is_no_stutter_of_the_games() {
        let long = |at, shown, took| raw(at, 1, &LongFrame { shown, took: took * MS, usual: 50 * MS, unexplained: took * MS });
        let more = [
            raw(100 * S, 1, &Mark { mark: 1, pictured: 1 }),
            // (Over right behind the press, so it began long before; and one the picture held up.)
            long(100 * S + 20 * MS, 5, 400),
            long(100 * S + 200 * MS, 6, 150),
        ];
        let mut journal = session(&more, true);
        journal.records.sort_by_key(|r| r.time);
        let text = of(&journal);
        for said in ["14:08:20  mark 1, with the picture ..mark-1.png", "1  mostly the picture of a mark", "1  mostly unexplained"] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        let (words, from, to) = marked(&journal, 1, 30.0).unwrap();
        assert_eq!((from, to), (70 * S, 102 * S));
        assert!(words.starts_with("Mark 1 at 14:08:20: what follows is about 14:07:50 to 14:08:22 only.") && words.contains("over 0.5 minutes in the world"), "{words}");
        assert!(marked(&journal, 2, 30.0).is_err());
    }

    #[test]
    fn a_session_that_broke_off_says_so() {
        assert!(of(&session(&[], false)).contains("stopped before the journal could be closed"));
        let empty = of(&Journal::read(&written(|_| {})[..]).unwrap());
        assert!(empty.contains("No frame of the world was recorded.") && empty.contains("Nothing was recorded."), "{empty}");
    }

    #[test]
    fn the_other_areas_have_a_line_each() {
        let at = |s: u64| (s * S, s);
        let mut more = Vec::new();
        for s in [5, 100, 189] {
            let (t, f) = at(s);
            more.push(raw(t, f, &FileTextures { finer: s, coarser: 2 * s, came_to_nothing: 0, shown: s, way: s * 3 * MS, longest_way: 90 * MS }));
            more.push(raw(t, f, &CardWork { busy: s as f64 / 2.0, warm: if s == 100 { f64::NAN } else { 70.0 } }));
            more.push(raw(t, f, &Streamed { used: s << 20, budget: 3328 << 20, refused: s - 5 }));
            more.push(raw(t, f, &Reads { files: s, failed: 0, stored: s << 20, unpacked: s << 21, waited: s * 4 * MS, longest: s * MS }));
            more.push(raw(t, f, &Place { x: s as f64 * 10.0, y: 0.0, z: 0.0, speed: 10.0 }));
            more.push(raw(t, f, &Moment { hour: s / 60, minute: s % 60, weather: 1, next_weather: 1, turned: 0.0, in_a_menu: u64::from(s == 100), loading: 0 }));
        }
        more.push(raw(189 * S, 189, &PictureSize { width: 2560, height: 1440, drawn_width: 1506, drawn_height: 847, generated: 1 }));
        // (Put somewhere else at the end.)
        more.push(raw(190 * S, 190, &Place { x: 1e6, y: 0.0, z: 0.0, speed: 0.0 }));
        let text = of(&session(&more, true));
        for said in [
            "Picture: 2560x1440, drawn 1506x847, 1 generated wanted for each.",
            "Textures: 184 times finer, 368 coarser, 0 changes came to nothing. Shown 3.0 ms after their first bytes, 90 at the most.",
            "Card: busy 72 % of a frame on average, 70 to 70 °C.",
            "Streamed: 144 MiB on average, 189 at the most, of 3328; no room 184 times.",
            "Reads: 184 from the game's files, 184 MiB there and 368 unpacked, 0 failed. Done 4.0 ms after they were asked for, 189 at the most.",
            "The camera went 0.9 km.",
            "01:40 at first by the game's own clock, 03:09 at the end; 50 % of the time in a menu, on the map or loading.",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("NaN") && !text.contains("Everything else"), "{text}");
    }

    #[test]
    fn trees_that_changed_in_sight() {
        assert!(!of(&session(&[], true)).contains("Trees"), "nobody asked for them");
        let change = |tree, view, from, to, distance, faded| TreeChange { tree, view, from, to, distance, border: 120.0, faded, missed: 0, new_rule: 0, size: 90.0, speed: 20.0, model: 3 };
        let given = |looks| Trees { view: 0, looks, groups: 2 * looks, trees: 500 * looks, in_sight: 3, out_of_sight: 40, unread: 0, flags: 0 };
        let more = [
            raw(20 * S, 1, &given(1)),
            raw(30 * S, 1, &change(1, 0, 4, 1, 119.0, 12)),
            raw(31 * S, 1, &change(2, 0, 4, 1, 60.0, 0)),
            raw(31 * S + MS, 1, &change(2, 1, 4, 1, 60.0, 0)),
            raw(40 * S, 1, &change(3, 1, 4, 1, 119.0, 0)),
            raw(41 * S, 1, &change(4, 0, 0, 1, 121.0, 9)),
            raw(50 * S, 1, &given(30)),
        ];
        let text = of(&session(&more, true));
        for said in [
            "In view 0: 500 trees each frame, 3 changes in sight, 40 out of it or too small to see.",
            "3 changes of trees themselves, by their kind:",
            "       2   67 %  by the rules: where the game wants it, faded",
            "       1   33 %  late: not where the game wants it",
            "Shadows and reflections of trees: 1 changed alone, 1 within a second of their tree.",
            "       1  detail 0 to detail 1                121    120      9     90",
            "14:07:11    90 pixels, 60 m away (border 120), detail 4 to detail 1: late",
            "trees: whether the upscaler",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("Everything else"), "{text}");
    }

    #[test]
    fn objects_that_changed_in_sight() {
        let more = [
            raw(20 * S, 1, &ObjectLooks { view: 0, looks: 10, objects: 30_000, in_sight: 1, out_of_sight: 7, unread: 2, off_place: 0, no_room: 0 }),
            raw(20 * S, 1, &ObjectLooks { view: 2, looks: 10, objects: 900, in_sight: 0, out_of_sight: 0, unread: 0, off_place: 0, no_room: 0 }),
            raw(30 * S, 1, &ObjectChange { object: 5, view: 0, from: 1, to: 2, distance: 61.0, border: 60.0, faded: 0, missed: 0, size: 200.0, speed: 9.0, model: 1, place: 2 }),
        ];
        let text = of(&session(&more, true));
        for said in [
            "Objects that changed in sight",
            "In view 0: 3000 objects each frame, 1 changes in sight, 7 out of it or too small to see; 2 times something could not be read.",
            "In view 2: 90 objects each frame. Their changes are not followed yet.",
            "1 changes of objects themselves, by their kind:",
            "       1  100 %  by the rules, but without a fade to speak of",
            "objects: those drawn in groups",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("trees"), "{text}");
    }

    #[test]
    fn shadows_that_changed_in_sight() {
        let change = |lamp, from, to, faded, with| LampShadow {
            lamp, from, to, distance: 12.0, reach: 9.0, faded, with_the_lamp: with, lamp_in_sight: 1, size: 300.0, speed: 2.0, picked: 5, place: 1,
        };
        let sun = |looks, map, end_1| SunShadows {
            looks, map, half_wanted: 40, jumps: 1, end_1, end_2: 30.0, end_3: 90.0, end_4: f64::NAN, pixel_1: 0.01, pixel_2: 0.03, pixel_3: 0.09, pixel_4: f64::NAN,
        };
        let more = [
            raw(20 * S, 1, &LampShadows { looks: 10, lamps: 900, wanting: 80, picked: 50, quarter: 0, half: 10, full: 20, double: 20, room: 16, without: 5, in_sight: 5, out_of_sight: 3 }),
            raw(20 * S, 1, &sun(10, 2048, 10.0)),
            raw(30 * S, 1, &change(1, 0, 3, 20, 0)),
            raw(31 * S, 1, &change(1, 3, 0, 0, 0)),
            raw(31 * S + 200 * MS, 1, &change(1, 0, 3, 0, 0)),
            raw(40 * S, 1, &change(2, 3, 4, 0, 0)),
            raw(41 * S, 1, &change(3, 2, 0, 0, 1)),
            raw(50 * S, 1, &SunJump { zone: 2, from: 30.0, to: 45.0, pixel_from: 0.03, pixel_to: 0.045, map_from: 2048, map_to: 2048, speed: 0.0 }),
            raw(55 * S, 1, &SunJump { zone: 1, from: 3.0, to: 5.0, pixel_from: 0.01, pixel_to: 0.02, map_from: 2048, map_to: 2048, speed: 0.0 }),
            raw(55 * S + 50 * MS, 1, &SunJump { zone: 1, from: 5.0, to: 7.0, pixel_from: 0.02, pixel_to: 0.03, map_from: 2048, map_to: 2048, speed: 0.0 }),
            raw(60 * S, 1, &sun(100, 1024, 14.0)),
        ];
        let text = of(&session(&more, true));
        for said in [
            "Each frame, on average: 90.0 lamps, 8.0 of them want a shadow, 5.0 have one (at most 16 can).",
            "Wanted one, lit something in the picture and had none: 0.5 each frame.",
            "1 times a lamp came or went itself",
            "       1   25 %  got a shadow that faded in",
            "       1   25 %  got a shadow all at once",
            "       1   25 %  lost their shadow all at once",
            "1 of them within a second",
            "       1  shadow 3 to shadow 4     12      0    300",
            "Their map is 1024 or 2048 pixels wide.",
            "zone 1: to 12 m on average (10 to 14); a pixel of the map covers 1.0 cm (1.0 to 1.0)",
            "In 40 frames the game wanted the map of half the size, and Tequila kept the large one. (The zones were laid out in 100;",
            "zone 2 at once: end 30.0 m to 45.0 m, a pixel 3.00 cm to 4.50 cm, map 2048 to 2048",
            "zone 1 in 2 steps over 0.1 s: end 3.0 m to 7.0 m, a pixel 1.00 cm to 3.00 cm",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("zone 4") && !text.contains("Everything else") && !text.contains("NaN"), "{text}");
        assert!(!of(&session(&[], true)).contains("Shadows of"), "nobody asked for them");
    }

    #[test]
    fn textures_coarser_than_wanted() {
        let look = |budget, waiting, short: u64, late: u64| Textures {
            wanted: 9000, for_budget: budget, waiting, on_their_way: 5, missing_for_budget: short << 20, missing_waiting: late << 20, groups: 700, groups_held_back: 40, pressed: 0, reserve: 0, unread: 0,
        };
        let change = |texture, from, to, wanted, allowed, loaded, lasted| TextureChange { texture, from, to, wanted, allowed, loaded, levels: 4, width: 2048, height: 1024, missing: 1 << 20, lasted: lasted * S };
        let queue = |n: u64| TextureQueue { asked: 100 * n, first_ones: 0, entries: 60 * n, pages: 0, busy: 3 * n, added: 37 * n, over_budget: 0, full: 0 };
        let more = [
            // (While it loads nothing counts.)
            raw(5 * S, 1, &look(9999, 9999, 9999, 9999)),
            raw(5 * S, 1, &queue(10)),
            raw(6 * S, 1, &change(8, 4, 3, 4, 4, 0, 0)),
            raw(20 * S, 1, &look(100, 10, 300, 0)),
            raw(30 * S, 1, &change(77, 0, 2, 4, 4, 2, 9)),
            raw(31 * S, 1, &change(77, 2, 3, 4, 4, 1, 1)),
            raw(32 * S, 1, &change(77, 3, 0, 4, 4, 4, 1)),
            raw(40 * S, 1, &change(78, 0, 1, 3, 2, 2, 9)),
            raw(41 * S, 1, &change(79, 4, 1, 4, 3, 0, 0)),
            raw(45 * S, 1, &change(79, 1, 4, 0, 0, 0, 4)),
            raw(50 * S, 1, &look(200, 20, 500, 60)),
            raw(50 * S, 1, &queue(20)),
        ];
        let text = of(&session(&more, true));
        for said in [
            "Wanted at a time: 9000 textures on average, in 700 groups.",
            "held back by the budget: 150 on average, 400 MiB short; at the worst 500 MiB at 14:07:30, for 200 textures",
            "not there yet: 20 on average, 30 MiB short; at the worst 60 MiB at 14:07:30, for 25 textures",
            "Looked at for the queue 1000 times, queued 370 times.",
            "       600  too many textures at once",
            "3 times a texture was coarser than wanted when it was looked at, 2 of them for 3 s or more, 1 for 10 s or more.",
            "14:07:20  texture 78: 10 s for want of budget, wanted 1024x512, had 512x256",
            "14:07:21  texture 79: 4 s for want of budget, wanted 2048x1024, had nothing",
            "14:07:10  texture 77: 2 s not there yet, wanted 2048x1024, had 256x128",
            "textures: whether a coarse one was in the picture",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("Everything else") && !text.contains("NaN"), "{text}");
        assert!(!of(&session(&[], true)).contains("coarser than"), "nobody asked for them");
    }

    #[test]
    fn days_and_names() {
        assert_eq!(date(0, 0), [1970, 1, 1, 0, 0, 0]);
        assert_eq!(stamp(1_767_100_000_000, 60), "2025-12-30-140640");
        assert_eq!(stamp(951_782_399_000, 0), "2000-02-28-235959");
        assert_eq!(stamp(951_782_400_000, 0), "2000-02-29-000000");
        assert_eq!(stamp(1_798_671_600_000, 60), "2026-12-31-000000");
        assert_eq!(stamp(1_798_671_600_000, -60), "2026-12-30-220000");
    }
}
