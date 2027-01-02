//! Reads the crash logs of a Tequila folder and says what the known crash signatures point at.
//!
//! The logs are untrusted and may be cut short anywhere: a line that cannot be read is skipped.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{BufReader, Read as _, Seek as _, SeekFrom};
use std::path::Path;

use crate::hitch::{Encoding, Lines};
use crate::json::{self, Value, obj, strings};

/// Only the end of a longer log is read.
const MAX_READ: u64 = 16 * 1024 * 1024;
/// Frames kept of one stack.
const MAX_FRAMES: usize = 256;
/// The native log has no process numbers, and its lines around a crash are a little older than the crash log's record.
const SAME_CRASH_SECS: i64 = 30;
/// How far apart a stall and a hang's stack may be and still tell of the same stand-still.
const STALL_SECS: u64 = 120;
/// How much older than its record the time inherited by a copy without a process number may be.
const STALE_COPY_SECS: i64 = 3600;
/// Before the message of a lost graphics card, in the crash log.
const GPU_FAILURE: &str = "host GPU failure: ";

/// The crash logs, below the root. The crash log comes first: its records have the time and process of a crash.
const LOGS: [&str; 4] = [
    "crashes.log",
    "data/crashes.log",
    "data/7952987A/crashes.jsonl",
    "native/tequila-native.log",
];

const ACHIEVEMENTS_CRASH: &str = "achievements.dll+0x6fd3a";
const ACHIEVEMENTS_RECURSION: &str = "achievements.dll+0x60f1d";
const OVERLAY_HANG: &str = "gameoverlayrenderer64.dll+0x6a0e0";
const OVERLAY_NULL: &str = "gameoverlayrenderer64.dll+0x87129";
const TITLE_WATCHDOG: &str = "tequila.exe+0x23cf683";

/// One crash, or several alike.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub kind: &'static str,
    pub signature: String,
    pub blame: Option<String>,
    pub confidence: &'static str,
    pub detail: &'static str,
    /// How many different crashes had this signature.
    pub count: usize,
    /// Unix time of the latest, if any log says one.
    pub last: Option<i64>,
}

#[derive(Debug, Default)]
pub struct CrashReport {
    pub sources: Vec<String>,
    pub findings: Vec<Finding>,
    pub warnings: Vec<String>,
}

struct Event {
    time: Option<i64>,
    pid: Option<i64>,
    finding: Finding,
}

fn finding(
    kind: &'static str,
    signature: String,
    blame: Option<&str>,
    confidence: &'static str,
    detail: &'static str,
) -> Finding {
    Finding {
        kind,
        signature,
        blame: blame.map(str::to_owned),
        confidence,
        detail,
        count: 1,
        last: None,
    }
}

/// One report of an exception, or one thread's stack.
#[derive(Default)]
struct Block {
    /// `(code, location)` if it began with an exception.
    exception: Option<(String, String)>,
    first_chance: bool,
    frames: Vec<String>,
}

/// A module or place without its folders, so that no path of the user's gets into a finding.
fn basename(place: &str) -> &str {
    place.rsplit(['/', '\\']).next().unwrap_or(place)
}

fn module_of(location: &str) -> &str {
    location.split_once('+').map_or(location, |(m, _)| m)
}

/// Whether a module can be a mod, and not the game's, Tequila's, Windows' or the driver's own.
fn is_mod(module: &str) -> bool {
    let lower = module.to_ascii_lowercase();
    let runtime = [
        "sdl3.dll",
        "sm86_backend.dll",
        "steam_api64.dll",
        "d3d12core.dll",
        "d3d12.dll",
        "dxgi.dll",
        "kernel32.dll",
        "ntdll.dll",
        "user32.dll",
        "combase.dll",
        "win32u.dll",
        "gameoverlayrenderer64.dll",
    ]
    .contains(&lower.as_str())
        || (lower.ends_with(".dll")
            && ["sl.", "vcruntime", "msvcp"]
                .iter()
                .any(|start| lower.starts_with(start)));
    if runtime {
        return false;
    }
    lower.ends_with(".asi")
        || (lower.ends_with(".dll")
            && ![
                "tequila",
                "larp",
                "ntdll",
                "kernel",
                "ucrtbase",
                "msvc",
                "vcruntime",
                "nv",
                "amd",
                "d3d",
                "dxgi",
                "igc",
                "igd",
                "igvk",
                "ig12",
                "intel",
            ]
            .iter()
            .any(|own| lower.starts_with(own)))
}

fn is_at(location: &str, known: &str) -> bool {
    location.eq_ignore_ascii_case(known)
}

/// What an exception is, going by its place and stack.
fn attribute(code: &str, location: &str, frames: &[String]) -> Finding {
    let signature = format!("{code} {location}");
    let has = |known: &str| frames.iter().any(|f| is_at(f, known));
    let recursions = frames
        .iter()
        .filter(|f| is_at(f, ACHIEVEMENTS_RECURSION))
        .count();
    if code == "0xc0000374" {
        finding(
            "heap_corruption",
            signature,
            None,
            "medium",
            "Memory was damaged before this point, so the place named is not the cause; try with mods off.",
        )
    } else if is_at(location, ACHIEVEMENTS_CRASH) {
        finding(
            "plugin_crash",
            signature,
            Some("Achievements.dll"),
            "high",
            "A known crash of the plugin; switch it off.",
        )
    } else if code == "0xc00000fd" && recursions >= 2 {
        finding(
            "stack_overflow",
            signature,
            Some("Achievements.dll"),
            "medium",
            "Achievements.dll calls itself until the stack is full, whichever library the fault is in.",
        )
    } else if code == "0xc00000fd"
        && location.starts_with("0x")
        && !frames.iter().any(|f| f.contains('+'))
    {
        // The address differs from run to run, so it is left out of the signature.
        finding(
            "stack_overflow",
            format!("{code} stack overflow without a stack"),
            None,
            "low",
            "The stack filled up and no module could be named.",
        )
    } else if is_at(location, TITLE_WATCHDOG) {
        finding(
            "watchdog_hang",
            signature,
            None,
            "high",
            "The game stood still and its watchdog ended it. The write to address 0 is how it does that, not a bug of its own.",
        )
    } else if location == "0x0" && has(OVERLAY_NULL) {
        finding(
            "overlay_crash",
            signature,
            Some("Steam overlay"),
            "medium",
            "Possible crash of the Steam overlay; try with the overlay off.",
        )
    } else if code == "0xc000001d" && is_mod(module_of(location)) {
        finding(
            "illegal_instruction",
            signature,
            Some(module_of(location)),
            "medium",
            "The mod uses an instruction this processor does not have; look for a build for older processors.",
        )
    } else {
        finding(
            "crash",
            signature,
            is_mod(module_of(location)).then(|| module_of(location)),
            "low",
            "Not a known signature.",
        )
    }
}

/// The stack of a hang in the Steam overlay, called by Streamline. Other places in the overlay are where its threads wait.
fn overlay_hang(frames: &[String]) -> bool {
    frames
        .iter()
        .position(|f| is_at(f, OVERLAY_HANG))
        .is_some_and(|at| {
            frames[at + 1..].iter().any(|f| {
                module_of(f)
                    .to_ascii_lowercase()
                    .starts_with("sl.interposer")
            })
        })
}

/// A GPU failure's message without the parts that differ between two alike: numbers other than Direct3D's codes, and folders.
fn normalized(message: &str) -> String {
    let words: Vec<String> = message
        .split_whitespace()
        .map(|word| {
            let lower = basename(word).to_ascii_lowercase();
            let mut out = String::new();
            let mut rest = lower.as_str();
            while let Some(first) = rest.chars().next() {
                let end = rest
                    .find(|c: char| !c.is_ascii_alphanumeric())
                    .unwrap_or(rest.len());
                if end == 0 {
                    out.push(first);
                    rest = &rest[first.len_utf8()..];
                    continue;
                }
                let part = &rest[..end];
                let number = first.is_ascii_digit() && !part.starts_with("0x887a");
                out.push_str(if number { "#" } else { part });
                rest = &rest[end..];
            }
            out
        })
        .collect();
    words.join(" ").chars().take(160).collect()
}

fn gpu_failure(line: &str) -> Option<Finding> {
    let (_, message) = line.split_once(GPU_FAILURE)?;
    Some(finding(
        "gpu_failure",
        format!("gpu failure: {}", normalized(message)),
        None,
        "high",
        "The graphics card or its driver stopped answering; update the driver, remove overclocks and try without frame generation.",
    ))
}

/// Seconds since 1970 of a `YYYY-MM-DDTHH:MM:SS` (UTC) at the start of `text`.
fn timestamp(text: &str) -> Option<i64> {
    let bytes = text.as_bytes().get(..19)?;
    let shaped = bytes.iter().enumerate().all(|(i, &b)| match i {
        4 | 7 => b == b'-',
        10 => b == b'T' || b == b' ',
        13 | 16 => b == b':',
        _ => b.is_ascii_digit(),
    });
    if !shaped {
        return None;
    }
    let number = |from: usize, to: usize| {
        bytes[from..to]
            .iter()
            .fold(0i64, |n, &b| n * 10 + i64::from(b - b'0'))
    };
    let (year, month, day) = (number(0, 4), number(5, 7), number(8, 10));
    // Days since 1970, with years that begin in March.
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + number(11, 13) * 3600 + number(14, 16) * 60 + number(17, 19))
}

/// `(code, location)` of a line that reports an exception.
fn exception(line: &str) -> Option<(String, String, bool)> {
    let (at, first_chance) = match line.find("unhandled exception ") {
        Some(at) => (at + "unhandled exception ".len(), false),
        None => (
            line.find("first-chance exception ")? + "first-chance exception ".len(),
            true,
        ),
    };
    let (code, rest) = line[at..].split_once(" at ")?;
    // A raw address is cut first: the details after it may name a module.
    let rest = if rest.starts_with("0x") {
        rest.split(" (").next()?
    } else {
        rest
    };
    let location = basename(place_of(rest).trim());
    (code.starts_with("0x") && !location.is_empty())
        .then(|| (code.to_ascii_lowercase(), location.to_owned(), first_chance))
}

/// The place ends after its offset, or before ` (read 0x...)`; a path may have spaces and brackets.
fn place_of(rest: &str) -> &str {
    match rest.find("+0x") {
        Some(plus) => {
            let digits = &rest[plus + 3..];
            let length = digits
                .find(|c: char| !c.is_ascii_hexdigit())
                .unwrap_or(digits.len());
            &rest[..plus + 3 + length]
        }
        None => rest.split(" (").next().unwrap_or(rest),
    }
}

fn frame(line: &str) -> Option<(u32, &str)> {
    let rest = line.trim_start().strip_prefix('#')?;
    let (number, location) = rest.split_once(' ')?;
    Some((number.parse().ok()?, location.trim()))
}

/// Whether a line reports that the antivirus kept a file from loading (Windows error 225).
fn blocked(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower.match_indices("error 225").any(|(at, found)| {
        !lower[at + found.len()..]
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_digit())
    })
}

/// The program file a line names, without its folders.
fn named_file(line: &str) -> Option<&str> {
    // After a folder or a quote the name is whole, spaces and all.
    let lower = line.to_ascii_lowercase();
    let end = [".dll", ".asi", ".exe"]
        .into_iter()
        .flat_map(|ext| lower.match_indices(ext).map(|(at, e)| at + e.len()))
        .filter(|&end| !lower[end..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        .min();
    if let Some(end) = end
        && let Some(start) = line[..end].rfind(['\\', '/', '"', '\'', '`'])
    {
        let name = &line[start + 1..end];
        if !name.contains([':', ',', '=', '(']) && !name.starts_with(' ') {
            return Some(name);
        }
    }
    line.split(|c: char| c.is_whitespace() || "\\/\"'`():,=".contains(c))
        .map(|word| word.trim_end_matches('.'))
        .find(|word| {
            let lower = word.to_ascii_lowercase();
            [".dll", ".asi", ".exe"].iter().any(|e| lower.ends_with(e))
        })
}

#[derive(Default)]
struct Reader {
    time: Option<i64>,
    pid: Option<i64>,
    block: Block,
    events: Vec<Event>,
    /// Kept until the whole log is read: they count only if the game stood still.
    overlay_hangs: Vec<(Option<i64>, Option<i64>)>,
    /// When, and in which process, the game stood still.
    stalls: Vec<(Option<i64>, Option<i64>)>,
}

/// Whether a stall and a hang, each as `(time, process)`, belong together.
fn same_stall(stall: (Option<i64>, Option<i64>), hang: (Option<i64>, Option<i64>)) -> bool {
    let process = match (stall.1, hang.1) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    process
        && match (stall.0, hang.0) {
            (Some(a), Some(b)) => a.abs_diff(b) <= STALL_SECS,
            _ => true,
        }
}

impl Reader {
    fn push(&mut self, finding: Finding) {
        self.events.push(Event {
            time: self.time,
            pid: self.pid,
            finding,
        });
    }

    fn flush(&mut self) {
        let block = std::mem::take(&mut self.block);
        if overlay_hang(&block.frames) {
            self.overlay_hangs.push((self.time, self.pid));
        }
        if let Some((code, location)) = block.exception {
            // Something may still take a first-chance exception; an instruction the processor lacks and a damaged heap are reported all
            // the same.
            if !block.first_chance || code == "0xc000001d" || code == "0xc0000374" {
                let found = attribute(&code, &location, &block.frames);
                if found.kind == "watchdog_hang" {
                    self.stalls.push((self.time, self.pid));
                }
                self.push(found);
            }
        }
    }

    fn line(&mut self, line: &str) {
        // The game's own words are not to be taken for ours.
        if line.trim_start().starts_with("title said") {
            return;
        }
        // A stack overflow is reported by address alone, with its module on the next line.
        if let Some(rest) = line.strip_prefix("  in ")
            && self.block.frames.is_empty()
            && let Some((code, location)) = &mut self.block.exception
            && code == "0xc00000fd"
            && location.starts_with("0x")
            && rest.contains("+0x")
        {
            *location = basename(place_of(rest).trim()).to_owned();
            return;
        }
        if let Some(header) = line.strip_prefix("unix time ") {
            self.flush();
            let (time, pid) = header.split_once(", process ").unwrap_or((header, ""));
            self.time = time.trim().parse().ok();
            self.pid = pid.trim().parse().ok();
            return;
        }
        if let Some(time) = timestamp(line) {
            self.flush();
            self.time = Some(time);
        }
        if line.contains("stalled frame") || line.contains("game stands still") {
            self.stalls.push((self.time, self.pid));
        }
        if let Some(found) = gpu_failure(line) {
            self.flush();
            self.push(found);
            return;
        }
        if blocked(line) {
            let file = named_file(line);
            let signature = format!("error 225 {}", file.unwrap_or("unknown file"));
            self.push(finding(
                "antivirus_block",
                signature,
                file,
                "high",
                "The antivirus blocked a file (Windows error 225); restore it and allow the Tequila folder.",
            ));
        }
        if let Some((code, location, first_chance)) = exception(line) {
            self.flush();
            self.block = Block {
                exception: Some((code, location)),
                first_chance,
                frames: Vec::new(),
            };
        } else if let Some((number, location)) = frame(line) {
            // A stack without a report begins anew at #0.
            if number == 0 && !self.block.frames.is_empty() {
                self.flush();
            }
            if self.block.frames.len() < MAX_FRAMES {
                self.block.frames.push(basename(location).to_owned());
            }
        } else if line.contains("  thread ") {
            self.flush();
        }
    }
}

/// The crashes one log's text tells of.
fn events_of(text: &str, time: Option<i64>, pid: Option<i64>) -> Vec<Event> {
    let mut reader = Reader {
        time,
        pid,
        ..Default::default()
    };
    text.lines().for_each(|line| reader.line(line));
    reader.flush();
    for (time, pid) in std::mem::take(&mut reader.overlay_hangs) {
        if reader
            .stalls
            .iter()
            .any(|&stall| same_stall(stall, (time, pid)))
        {
            reader.events.push(Event {
                time,
                pid,
                finding: finding(
                    "overlay_hang",
                    format!("hang {OVERLAY_HANG} <- sl.interposer"),
                    Some("Steam overlay"),
                    "medium",
                    "Possible hang between the Steam overlay and Streamline; try with the overlay off.",
                ),
            });
        }
    }
    reader.events
}

/// One JSON record per line. A record's report is its text, or its code, place and frames.
fn events_of_jsonl(text: &str, unreadable: &mut usize) -> Vec<Event> {
    let mut events = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(record @ Value::Obj(_)) = json::parse(line) else {
            *unreadable += 1;
            continue;
        };
        let first = |keys: &[&str]| keys.iter().find_map(|k| record.get(k));
        let number = |v: &Value| match v {
            Value::Int(n) => Some(*n),
            Value::Float(f) => Some(*f as i64),
            Value::Str(s) => s.parse().ok().or_else(|| timestamp(s)),
            _ => None,
        };
        let time = first(&["timestamp", "time", "unix_time", "ts"]).and_then(number);
        let pid = first(&["pid", "process"]).and_then(number);
        let mut report = first(&["text", "message", "report"])
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if exception(report.lines().next().unwrap_or_default()).is_none() {
            let text_of = |keys: &[&str]| first(keys).and_then(Value::as_str);
            let place = match (text_of(&["module"]), text_of(&["offset"])) {
                (Some(module), Some(offset)) => Some(format!("{module}+{offset}")),
                _ => text_of(&["location", "address"]).map(str::to_owned),
            };
            if let (Some(code), Some(place)) = (text_of(&["code", "exception"]), place) {
                let mut built = format!("unhandled exception {code} at {place}\n");
                let frames = first(&["frames", "stack"]).and_then(Value::as_arr);
                for (i, f) in frames
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .enumerate()
                {
                    let _ = writeln!(built, "  #{i} {f}");
                }
                built.push_str(&report);
                report = built;
            }
        }
        events.extend(events_of(&report, time, pid));
    }
    events
}

/// Drops what two records say of one crash, then counts alike crashes together.
fn collect(events: Vec<Event>) -> Vec<Finding> {
    let mut seen: Vec<Event> = Vec::new();
    // Records that have already taken in an older copy.
    let mut claimed = Vec::new();
    for event in events {
        let again = seen.iter().any(|old| {
            old.finding.signature == event.finding.signature
                && match (old.pid, event.pid) {
                    (Some(a), Some(b)) => {
                        a == b
                            && match (old.time, event.time) {
                                (Some(a), Some(b)) => a.abs_diff(b) <= SAME_CRASH_SECS as u64,
                                (a, b) => a == b,
                            }
                    }
                    _ => match (old.time, event.time) {
                        (Some(a), Some(b)) => a.abs_diff(b) <= SAME_CRASH_SECS as u64,
                        (a, b) => a == b,
                    },
                }
        });
        if again {
            continue;
        }
        // The native log has no process numbers: its copy of a record is untimed, or has the time of an earlier line.
        if event.pid.is_none() {
            let alike = |old: &Event| old.finding.signature == event.finding.signature;
            let record = seen.iter().enumerate().position(|(at, old)| {
                alike(old)
                    && old.pid.is_some()
                    && !claimed.contains(&at)
                    && match (old.time, event.time) {
                        (_, None) => true,
                        (Some(a), Some(b)) => (0..=STALE_COPY_SECS).contains(&a.saturating_sub(b)),
                        (None, _) => false,
                    }
            });
            if let Some(at) = record {
                claimed.push(at);
                continue;
            }
            if event.time.is_none() && seen.iter().any(alike) {
                continue;
            }
        }
        seen.push(event);
    }
    let mut groups: BTreeMap<(&'static str, String), Finding> = BTreeMap::new();
    for event in seen {
        let mut found = event.finding;
        found.last = event.time;
        groups
            .entry((found.kind, found.signature.clone()))
            .and_modify(|g| {
                g.count += 1;
                g.last = g.last.max(found.last);
            })
            .or_insert(found);
    }
    let mut findings: Vec<Finding> = groups.into_values().collect();
    // Known causes first, then the latest.
    findings.sort_by_key(|f| {
        let rank = match f.confidence {
            "high" => 0,
            "medium" => 1,
            _ => 2,
        };
        (rank, std::cmp::Reverse(f.last))
    });
    findings
}

/// The end of a file as text, in the encoding its first bytes tell of.
fn read_end(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let length = file.metadata()?.len();
    let mut head = Vec::new();
    (&mut file).take(3).read_to_end(&mut head)?;
    let (encoding, mark) = Encoding::of(&head);
    let mark = mark as u64;
    let mut start = length.saturating_sub(MAX_READ).max(mark);
    if encoding != Encoding::Utf8 {
        // Do not begin in the middle of a unit.
        start += (start - mark) % 2;
    }
    file.seek(SeekFrom::Start(start))?;
    let mut text = String::new();
    for line in Lines::new(BufReader::new(file.take(MAX_READ)), encoding) {
        text.push_str(&line?);
        text.push('\n');
    }
    Ok(text)
}
/// Reads whichever crash logs the folder has. Never fails: a log that cannot be read is a warning.
pub fn analyze(root: &Path) -> CrashReport {
    let mut report = CrashReport::default();
    let mut events = Vec::new();
    for log in LOGS {
        let text = match read_end(&root.join(log)) {
            Ok(text) => text,
            Err(why) => {
                if why.kind() != std::io::ErrorKind::NotFound {
                    report.warnings.push(format!("cannot read {log}: {why}"));
                }
                continue;
            }
        };
        report.sources.push(log.to_owned());
        if log.ends_with(".jsonl") {
            let mut unreadable = 0;
            events.extend(events_of_jsonl(&text, &mut unreadable));
            if unreadable > 0 {
                report
                    .warnings
                    .push(format!("{log}: {unreadable} unreadable lines skipped"));
            }
        } else {
            events.extend(events_of(&text, None, None));
        }
    }
    report.findings = collect(events);
    report
}

impl CrashReport {
    pub fn to_json(&self) -> json::Value {
        let findings = self.findings.iter().map(|f| {
            obj([
                ("kind", json::str(f.kind)),
                ("signature", json::str(&f.signature)),
                ("blame", f.blame.as_ref().map_or(Value::Null, json::str)),
                ("confidence", json::str(f.confidence)),
                ("detail", json::str(f.detail)),
                ("count", Value::Int(f.count as i64)),
                ("last_unix_time", f.last.map_or(Value::Null, Value::Int)),
            ])
        });
        obj([
            ("schema", Value::Int(1)),
            ("findings", Value::Arr(findings.collect())),
            ("sources", strings(&self.sources)),
            ("warnings", strings(&self.warnings)),
        ])
    }

    pub fn summary(&self) -> String {
        let mut out = String::new();
        if self.sources.is_empty() {
            out.push_str("No crash logs found.\n");
        } else if self.findings.is_empty() {
            out.push_str("No crashes recognised in the logs.\n");
        }
        for f in &self.findings {
            let _ = writeln!(
                out,
                "{} x{} [{}] {}{}\n  {}",
                f.kind,
                f.count,
                f.confidence,
                f.signature,
                f.blame
                    .as_ref()
                    .map(|b| format!(" -> {b}"))
                    .unwrap_or_default(),
                f.detail
            );
        }
        for warning in &self.warnings {
            let _ = writeln!(out, "Warning: {warning}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<Finding> {
        collect(events_of(text, None, None))
    }

    fn one(text: &str) -> Finding {
        let mut all = found(text);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    fn record(time: i64, pid: i64, body: &str) -> String {
        format!("unix time {time}, process {pid}\n{body}\n")
    }

    const PLUGIN: &str = "larp: unhandled exception 0xc0000005 at Achievements.dll+0x6fd3a (read 0x10: nothing mapped there)\n  #0  Achievements.dll+0x6fd3a";

    #[test]
    fn achievements_crash() {
        let f = one(&record(100, 1, PLUGIN));
        assert_eq!(
            (f.kind, f.blame.as_deref(), f.confidence, f.last),
            ("plugin_crash", Some("Achievements.dll"), "high", Some(100))
        );
    }

    #[test]
    fn achievements_recursion_under_sdl() {
        let f = one(
            "larp: unhandled exception 0xc00000fd at SDL3.dll+0x3a75f\n  rax 0x0\n  #0  SDL3.dll+0x3a75f\n  #1  Achievements.dll+0x60f1d\n  #2  Achievements.dll+0x60f1d\n",
        );
        assert_eq!(
            (f.kind, f.blame.as_deref(), f.confidence),
            ("stack_overflow", Some("Achievements.dll"), "medium")
        );
    }

    const HANG: &str = "2026-12-31T00:54:25.250185Z  WARN engine: stalled frame, capturing thread stacks before the watchdog\n";

    #[test]
    fn overlay_hang_needs_the_busy_place_streamline_and_a_stall() {
        let stack = |at: &str| {
            format!(
                "2026-12-31T00:54:25.250985Z  WARN larp_loader::stacks:   thread 7 \"\" start x\n    #0  ntdll.dll+0x1\n    #1  gameoverlayrenderer64.dll+{at}\n    #2  sl.interposer.dll+0x3bcbd\n"
            )
        };
        let f = one(&format!("{HANG}{}", stack("0x6a0e0")));
        assert_eq!((f.kind, f.confidence), ("overlay_hang", "medium"));
        assert!(found(&stack("0x6a0e0")).is_empty());
        for idle in ["0x9f833", "0x9f733"] {
            assert!(found(&format!("{HANG}{}", stack(idle))).is_empty());
        }
    }

    #[test]
    fn overlay_null_call() {
        let f = one(
            "larp: unhandled exception 0xc0000005 at 0x0 (execute 0x0: nothing mapped there)\n  #0  0x0\n  #1  gameoverlayrenderer64.dll+0x87129\n",
        );
        assert_eq!(
            (f.kind, f.blame.as_deref()),
            ("overlay_crash", Some("Steam overlay"))
        );
    }

    #[test]
    fn the_watchdog_is_not_a_null_pointer_bug() {
        let f = one(
            "larp: first-chance exception 0xc0000005 at tequila.exe+0x23cf683 (write 0x0: nothing mapped there)\n  #0  tequila.exe+0x23cf683\nlarp: unhandled exception 0xc0000005 at tequila.exe+0x23cf683 (write 0x0: nothing mapped there)\n  #0  tequila.exe+0x23cf683\n",
        );
        assert_eq!(
            (f.kind, f.blame.as_deref(), f.count),
            ("watchdog_hang", None, 1)
        );
    }

    #[test]
    fn illegal_instruction_in_a_mod() {
        let f = one(
            "larp: first-chance exception 0xc000001d at BetterExhaustFlames.asi+0x1270 (code 62 f1 7c)\n",
        );
        assert_eq!(
            (f.kind, f.blame.as_deref()),
            ("illegal_instruction", Some("BetterExhaustFlames.asi"))
        );
    }

    #[test]
    fn antivirus_block() {
        let f = one(
            "WARN mods: cannot load C:\\Games\\mods\\menu.asi: the file contains a virus (os error 225)\n",
        );
        assert_eq!(
            (f.kind, f.blame.as_deref()),
            ("antivirus_block", Some("menu.asi"))
        );
        assert!(found("os error 2250\n").is_empty());
    }

    #[test]
    fn one_crash_in_two_logs_counts_once() {
        let time = timestamp("2026-12-28T10:57:56Z").unwrap();
        let mut events = events_of(&record(time, 5, PLUGIN), None, None);
        events.extend(events_of(&record(time, 5, PLUGIN), None, None));
        events.extend(events_of(
            &format!("2026-12-28T10:57:50.1Z  INFO x\n{PLUGIN}\n"),
            None,
            None,
        ));
        events.extend(events_of(&record(time + 600, 6, PLUGIN), None, None));
        let all = collect(events);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].count, all[0].last), (2, Some(time + 600)));
    }

    #[test]
    fn timestamps() {
        assert_eq!(timestamp("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(timestamp("2000-03-01T00:00:01"), Some(951_868_801));
        assert_eq!(timestamp("larp: unhandled exception"), None);
    }

    #[test]
    fn jsonl_skips_a_cut_line() {
        let text = concat!(
            r#"{"timestamp":100,"pid":2,"code":"0xc0000005","module":"Achievements.dll","offset":"0x6fd3a"}"#,
            "\n",
            r#"{"time":200,"pid":3,"text":"larp: unhandled exception 0xc000001d at a.asi+0x1"}"#,
            "\n",
            r#"{"timestamp":300,"pi"#,
        );
        let mut unreadable = 0;
        let all = collect(events_of_jsonl(text, &mut unreadable));
        assert_eq!(unreadable, 1);
        let kinds: Vec<_> = all.iter().map(|f| f.kind).collect();
        assert_eq!(kinds, ["plugin_crash", "illegal_instruction"]);
    }

    #[test]
    fn a_folder_without_logs() {
        let report = analyze(Path::new("no-such-folder-for-crashes"));
        assert!(report.sources.is_empty() && report.findings.is_empty());
        assert!(report.summary().contains("No crash logs"));
        assert!(report.to_json().get("findings").is_some());
    }

    #[test]
    fn gpu_failures_are_grouped_by_message() {
        let all = found(&format!(
            "{}{}",
            record(
                100,
                1,
                "larp: host GPU failure: fence 12 timed out after 2000 ms"
            ),
            record(
                900,
                2,
                "larp: host GPU failure: fence 57 timed out after 2001 ms"
            )
        ));
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!((all[0].kind, all[0].count), ("gpu_failure", 2));
        let removed = one("larp: host GPU failure: device removed (0x887a0006)\n");
        assert!(removed.signature.contains("0x887a0006"));
    }

    #[test]
    fn heap_corruption_blames_nobody() {
        let f = one("larp: unhandled exception 0xc0000374 at ntdll.dll+0x1234\n");
        assert_eq!((f.kind, f.blame), ("heap_corruption", None));
    }

    #[test]
    fn raw_stack_overflows_share_a_signature() {
        let all = found(&format!(
            "{}{}",
            record(
                100,
                1,
                "larp: unhandled exception 0xc00000fd at 0x1234 (write 0x1: x)"
            ),
            record(900, 2, "larp: unhandled exception 0xc00000fd at 0x5678")
        ));
        assert_eq!(all.len(), 1, "{all:?}");
        assert_eq!((all[0].count, all[0].blame.as_deref()), (2, None));
    }

    #[test]
    fn one_process_a_second_apart_counts_once() {
        let all = found(&format!(
            "{}{}",
            record(100, 1, PLUGIN),
            record(101, 1, PLUGIN)
        ));
        assert_eq!((all.len(), all[0].count), (1, 1));
    }

    #[test]
    fn runtime_libraries_are_not_mods() {
        for name in [
            "SDL3.dll",
            "sl.common.dll",
            "MSVCP140.dll",
            "steam_api64.dll",
        ] {
            assert!(!is_mod(name), "{name}");
        }
        assert!(is_mod("menu.dll"));
    }

    #[test]
    fn a_stack_overflow_names_the_module_of_the_next_line() {
        let f = one(
            "larp: unhandled exception 0xc00000fd at 0x7ff612 (rsp 0x10)\n  in D:\\My Games\\mods\\deep.asi+0x40\n",
        );
        assert_eq!(f.signature, "0xc00000fd deep.asi+0x40");
        assert_eq!(f.blame.as_deref(), Some("deep.asi"));
    }

    #[test]
    fn details_of_a_raw_address_are_not_the_place() {
        let f = one("larp: unhandled exception 0xc0000005 at 0x0 (read 0x1, in X.dll+0x10)\n");
        assert_eq!((f.signature.as_str(), f.blame), ("0xc0000005 0x0", None));
    }

    #[test]
    fn names_with_spaces_and_the_games_words() {
        assert_eq!(
            named_file("cannot load C:\\a b\\My Mod.asi: os error 225"),
            Some("My Mod.asi")
        );
        assert_eq!(named_file("cannot load menu.asi: x"), Some("menu.asi"));
        assert!(
            found("  title said: larp: unhandled exception 0xc0000005 at a.dll+0x1\n").is_empty()
        );
        for name in ["user32.dll", "igc64.dll", "gameoverlayrenderer64.dll"] {
            assert!(!is_mod(name), "{name}");
        }
    }

    #[test]
    fn older_and_untimed_native_copies_count_once() {
        for head in ["", "1970-01-01T00:00:10Z  INFO x\n"] {
            let mut events = events_of(&record(500, 1, PLUGIN), None, None);
            events.extend(events_of(&format!("{head}{PLUGIN}\n"), None, None));
            assert_eq!(collect(events)[0].count, 1, "{head:?}");
        }
    }

    #[test]
    fn modules_lose_their_folders() {
        let f = one(
            "larp: unhandled exception 0xc000001d at D:\\Games (x86)\\me\\mods\\a.asi+0x12 (code 62)\n",
        );
        assert_eq!(f.blame.as_deref(), Some("a.asi"));
        assert_eq!(f.signature, "0xc000001d a.asi+0x12");
    }
}
