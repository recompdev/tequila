//! Two journals side by side: first whether they can be compared at all, then the numbers the summary says of each, and the difference.
use std::fmt::Write as _;

use crate::file::Journal;
use crate::summary::{self, Kept, Numbers, Part, Witness, clock, stamp};

/// A difference of less than this much of the larger one is not worth a thought. (A rule of thumb: two drives of one build differ by more.)
const SMALL: f64 = 0.1;
/// So few things on both sides say nothing of how often they happen.
const FEW: f64 = 5.0;
/// Where one session is so many times as long in the world as the other, or one is shorter than that many minutes, it is said.
const UNEQUAL: f64 = 1.5;
const SHORT: f64 = 3.0;
/// So wide is the column of the names: the longest has 86 letters.
const NAMES: usize = 88;
/// Variables that are another one at each start and say nothing of how the game ran.
const EACH_START: [&str; 2] = ["LARP_PC_ADAPTER_LUID", "TEQUILA_STARTER"];

/// The parts in their order. (That of the first, whether they can be compared, is told before them.)
const PARTS: [(Part, &str); 13] = [
    (Part::Frames, "Frames"),
    (Part::Long, "Long frames and what they are put down to"),
    (Part::Ssd, "SSD and reading"),
    (Part::Card, "The card and its memory"),
    (Part::Makers, "The card's memory by who made it"),
    (Part::Targets, "The engine's own textures"),
    (Part::Buffers, "Buffers"),
    (Part::Textures, "Textures of the game's files"),
    (Part::PopIn, "Pop-in"),
    (Part::World, "Cars and people"),
    (Part::Reflections, "Reflections"),
    (Part::Picture, "The picture"),
    (Part::Shaders, "Shaders"),
];

/// What the two files are called, without their folders.
pub fn of(first: &Journal, second: &Journal, names: [&str; 2]) -> String {
    let both = [first, second];
    let numbers = both.map(summary::numbers);
    let mut text = String::from("Two Tequila journals side by side\n");
    for (letter, (j, name)) in ["A", "B"].into_iter().zip(both.into_iter().zip(names)) {
        let day = &stamp(j.head.began, j.head.ahead)[..10];
        let _ = writeln!(text, "{letter}: {name}, {day}, {} to {}", clock(&j.head, 0), clock(&j.head, j.lasted()));
    }
    text += "Two drives by hand are not a benchmark: what differs below can come from where and how one drove. A difference is marked \"small\" under a tenth of \
             the larger number, \"few\" where there were fewer than 5 things on both sides. Both are rules of thumb, not statistics. No mark is no proof.\n";
    can(&mut text, both, &numbers);
    for (part, title) in PARTS {
        section(&mut text, part, title, both, &numbers);
    }
    named(&mut text, &numbers);
    text
}

fn title(text: &mut String, title: &str) {
    let _ = writeln!(text, "\n{title}\n{}", "-".repeat(title.chars().count()));
}

/// Whether the two can be compared.
fn can(text: &mut String, both: [&Journal; 2], numbers: &[Numbers; 2]) {
    title(text, "Can they be compared?");
    let mut warnings: Vec<String> = Vec::new();
    for what in ["Tequila", "game program", "PC", "card", "driver"] {
        let [a, b] = both.map(|j| steady(j.fact(what).unwrap_or("not recorded")));
        if a == b {
            let _ = writeln!(text, "{what}, both: {a}");
        } else {
            let _ = writeln!(text, "{what}:\n  A: {a}\n  B: {b}");
            warnings.push(format!("{what} differs"));
        }
    }
    let [a, b] = both.map(|j| (j.head.level, j.head.every.clone(), j.head.areas.iter().filter(|a| a.2 > 0).map(|a| a.1.clone()).collect::<Vec<_>>().join(", ")));
    if a == b {
        let _ = writeln!(text, "Level, how often and areas, both: {}, {}, {}", a.0, a.1, a.2);
    } else {
        let _ = writeln!(text, "Level, how often and areas:\n  A: {}, {}, {}\n  B: {}, {}, {}", a.0, a.1, a.2, b.0, b.1, b.2);
        warnings.push("level, frequency or areas differ: what only one asked for is \"not recorded\", and a higher level costs more".into());
    }
    for what in ["settings", "variables"] {
        let mut differ = differences(&at_the_end(both[0], what), &at_the_end(both[1], what));
        differ.retain(|d| !EACH_START.contains(&d.0.as_str()));
        if differ.is_empty() {
            let _ = writeln!(text, "{what}: the same");
        } else {
            let _ = writeln!(text, "{what} that differ (A, then B):");
            for (key, a, b) in &differ {
                let _ = writeln!(text, "  {key}: {a} | {b}");
            }
            warnings.push(format!("{} of the {what} differ", differ.len()));
        }
    }
    for (letter, j) in ["A", "B"].into_iter().zip(both) {
        match j.end {
            None => warnings.push(format!("{letter} was not closed: the game or the PC stopped, and its last moments may be missing")),
            Some(end) if end.dropped > 0 => warnings.push(format!("{letter} dropped {} records", end.dropped)),
            _ => {}
        }
        if j.cut {
            warnings.push(format!("{letter} has a damaged end"));
        }
        if j.skipped > 0 {
            warnings.push(format!("{letter} has {} records of kinds it does not describe", j.skipped));
        }
        for (time, what, said) in &j.later {
            if what == "stopped" || what == "not available" {
                warnings.push(format!("{letter}, {}: {what}: {said}", clock(&j.head, *time)));
            }
        }
        let settings = pairs(j.fact("settings"));
        let changed = j.later.iter().filter(|l| settings.iter().any(|s| s.0 == l.1)).count();
        if changed > 0 {
            warnings.push(format!("in {letter} settings were changed {changed} times while it ran"));
        }
    }
    let [a, b] = [0, 1].map(|at| numbers[at].minutes_in_world);
    if a.min(b) < SHORT {
        warnings.push(format!("one has less than {SHORT:.0} minutes in the world"));
    }
    if a.max(b) > UNEQUAL * a.min(b) {
        warnings.push("one is much longer in the world than the other: what piles up with time (memory, textures) is not alike".into());
    }
    rows(text, Part::Can, both, numbers);
    if warnings.is_empty() {
        let _ = writeln!(text, "Nothing in the files speaks against comparing them. Whether the road and the driving were alike, they can only hint at (above).");
    } else {
        let _ = writeln!(text, "Mind this before reading on:");
        for warning in warnings {
            let _ = writeln!(text, "  - {warning}");
        }
    }
}

/// What is said of the PC, without the memory that was free just then.
fn steady(said: &str) -> String {
    said.split(", ").filter(|part| !part.ends_with(" free")).collect::<Vec<_>>().join(", ")
}

/// A fact of the sort `a=1, b=2`, taken apart.
fn pairs(said: Option<&str>) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = Vec::new();
    for part in said.unwrap_or_default().split(", ") {
        match part.split_once('=') {
            Some((key, value)) => all.push((key.to_owned(), value.to_owned())),
            // (A value with a comma of its own.)
            None => {
                if let Some(last) = all.last_mut() {
                    let _ = write!(last.1, ", {part}");
                }
            }
        }
    }
    all
}

/// Those pairs as they stood at the end: a setting that was changed while the game ran has a fact of its own.
fn at_the_end(j: &Journal, what: &str) -> Vec<(String, String)> {
    let mut all = pairs(j.fact(what));
    for (key, value) in &mut all {
        if let Some(later) = j.later.iter().rev().find(|l| l.1 == *key) {
            value.clone_from(&later.2);
        }
    }
    all
}

fn differences(a: &[(String, String)], b: &[(String, String)]) -> Vec<(String, String, String)> {
    let get = |all: &[(String, String)], key: &str| all.iter().find(|p| p.0 == key).map_or_else(|| "not set".to_owned(), |p| p.1.clone());
    let mut keys: Vec<&String> = a.iter().chain(b).map(|p| &p.0).collect();
    keys.sort_unstable();
    keys.dedup();
    keys.into_iter().map(|key| (key.clone(), get(a, key), get(b, key))).filter(|d| d.1 != d.2).collect()
}

/// Whether a number a file lacks is none there.
fn measured(j: &Journal, witness: Witness) -> bool {
    let (Witness::Has(name) | Witness::Asked(name)) = witness;
    let Some(at) = j.kinds.iter().position(|k| k.name == name) else { return false };
    match witness {
        Witness::Has(_) => j.records.iter().any(|r| r.kind == at),
        Witness::Asked(_) => j.head.areas.iter().any(|a| a.0 == j.kinds[at].area && a.2 >= j.kinds[at].level),
    }
}

/// One line of a part, with what each file says.
struct Line<'a> {
    one: &'a Kept,
    is: [Option<f64>; 2],
    count: [f64; 2],
}

fn lines<'a>(part: Part, both: [&Journal; 2], numbers: &'a [Numbers; 2]) -> Vec<Line<'a>> {
    let same = |a: &Kept, b: &Kept| a.part == b.part && a.name == b.name && a.unit == b.unit;
    let mut lines: Vec<Line> = Vec::new();
    for (side, own) in numbers.iter().enumerate() {
        // (A part of the summary says "none" without looking whether its kind was asked for. Where it was not, that is not known.)
        let unknown = |k: &Kept| k.count == Some(0.0) && k.none.is_some_and(|witness| !measured(both[side], witness));
        for kept in own.kept.iter().filter(|k| k.part == part && !unknown(k)) {
            let at = lines.iter().position(|l| same(l.one, kept)).unwrap_or_else(|| {
                lines.push(Line { one: kept, is: [None; 2], count: [0.0; 2] });
                lines.len() - 1
            });
            (lines[at].is[side], lines[at].count[side]) = (Some(kept.value), kept.count.unwrap_or(0.0));
        }
    }
    for line in &mut lines {
        for side in 0..2 {
            if line.is[side].is_none() && line.one.none.is_some_and(|witness| measured(both[side], witness)) {
                line.is[side] = Some(0.0);
            }
        }
    }
    lines.retain(|l| l.is != [Some(0.0); 2]);
    lines
}

fn number(n: f64) -> String {
    match n.abs() {
        a if a >= 100.0 || n.fract() == 0.0 => format!("{n:.0}"),
        a if a >= 10.0 => format!("{n:.1}"),
        _ => format!("{n:.2}"),
    }
}

fn rows(text: &mut String, part: Part, both: [&Journal; 2], numbers: &[Numbers; 2]) -> bool {
    let lines = lines(part, both, numbers);
    if lines.is_empty() {
        return false;
    }
    let _ = writeln!(text, "{:<NAMES$} {:>13} {:>13} {:>9}", "", "A", "B", "B - A");
    for line in lines {
        let said = |n: Option<f64>| n.map_or_else(|| "not recorded".to_owned(), number);
        let (mut difference, mut mark) = (String::new(), "");
        if let [Some(a), Some(b)] = line.is {
            let d = b - a;
            difference = format!("{}{}", if d > 0.0 { "+" } else { "" }, number(d));
            if line.one.count.is_some() && line.count[0] < FEW && line.count[1] < FEW {
                mark = "  few";
            } else if d.abs() < SMALL * a.abs().max(b.abs()) {
                mark = "  small";
            }
        }
        let name = format!("{} ({})", line.one.name, line.one.unit);
        let _ = writeln!(text, "{name:<NAMES$} {:>13} {:>13} {difference:>9}{mark}", said(line.is[0]), said(line.is[1]));
    }
    true
}

fn section(text: &mut String, part: Part, name: &str, both: [&Journal; 2], numbers: &[Numbers; 2]) {
    let mut own = String::new();
    title(&mut own, name);
    if rows(&mut own, part, both, numbers) {
        *text += &own;
    } else {
        let _ = writeln!(own, "Not recorded in either, or nothing of it happened.");
        *text += &own;
    }
}

/// Things with a name that lasts, and how many of them the two have in common.
fn named(text: &mut String, numbers: &[Numbers; 2]) {
    let mut what: Vec<&str> = numbers.iter().flat_map(|n| n.seen.keys().copied()).collect();
    what.sort_unstable();
    what.dedup();
    if what.is_empty() {
        return;
    }
    title(text, "The same things in both");
    for what in what {
        let [a, b] = [0, 1].map(|at| numbers[at].seen.get(what));
        let common = a.zip(b).map_or(0, |(a, b)| a.intersection(b).count());
        let _ = writeln!(text, "{what}: {} in A, {} in B, {common} of them in both", a.map_or(0, |a| a.len()), b.map_or(0, |b| b.len()));
    }
    let _ = writeln!(text, "(Much in common points at the things themselves, or at the same road. Little in common can simply be another road.)");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::raw;
    use crate::kinds::{CardMemory, LongFrame};
    use crate::summary::tests::session;

    const S: u64 = 1_000_000_000;
    const MS: u64 = 1_000_000;

    /// The numbers of the line that begins so: A, B and the difference.
    fn line(text: &str, begins: &str) -> Vec<String> {
        let line = text.lines().find(|l| l.starts_with(begins)).unwrap_or_else(|| panic!("{begins}\n\n{text}"));
        line.get(NAMES..).unwrap_or_default().split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn two_sessions_side_by_side() {
        let long = |s: u64| raw(s * S, s, &LongFrame { shown: s, took: 400 * MS, usual: 50 * MS, unexplained: 340 * MS });
        let memory = raw(189 * S, 189, &CardMemory { used: 9000 << 20, budget: 7616 << 20, beside: 0, beside_budget: 1, moved_out: 0 });
        let a = session(&[long(20), long(30), long(40)], true);
        let b = session(&[memory], true);
        let text = of(&a, &b, ["a.tqj", "b.tqj"]);
        for said in ["A: a.tqj, 2025-12-30", "not a benchmark", "Level, how often and areas, both: 1, 1 s, always, vram", "settings: the same"] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert_eq!(line(&text, "minutes in the world"), ["3", "3", "0", "small"]);
        // (B has frames and no long one: none, not unknown.)
        assert_eq!(line(&text, "frames half as long again"), ["1", "0", "-1", "few"]);
        assert_eq!(line(&text, "the most in use"), ["7832", "9000", "+1168"]);
        assert!(!text.contains("NaN"), "{text}");
    }

    #[test]
    fn what_a_file_lacks_is_not_recorded() {
        let a = session(&[], true);
        let b = Journal { kinds: a.kinds.clone(), head: a.head.clone(), end: a.end, ..Journal::default() };
        let text = of(&a, &b, ["a.tqj", "b.tqj"]);
        assert!(line(&text, "frames a second").starts_with(&["20".into(), "not".into(), "recorded".into()]), "{text}");
        assert!(text.contains("one has less than 3 minutes in the world"), "{text}");
    }

    #[test]
    fn free_memory_does_not_make_it_another_pc() {
        assert_eq!(steady("a processor; 15.3 GiB of memory, 6.3 free, 35.3 with the page file"), "a processor; 15.3 GiB of memory, 35.3 with the page file");
    }

    #[test]
    fn settings_are_told_apart_by_their_names() {
        let a = pairs(Some("grass=high, size=1, 5, shadows=low"));
        assert_eq!(a[1], ("size".to_owned(), "1, 5".to_owned()));
        let b = pairs(Some("grass=low, size=1, 5"));
        let differ = differences(&a, &b);
        assert_eq!(differ.len(), 2);
        assert_eq!(differ[1], ("shadows".to_owned(), "low".to_owned(), "not set".to_owned()));
    }
}
