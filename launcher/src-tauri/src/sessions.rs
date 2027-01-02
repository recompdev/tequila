//! The game's last sessions as `launcher.log` tells them. That file goes on forever and holds every start, of both
//! engines, so it is read from its end: only what the last few starts wrote.

use std::{
    collections::{BTreeMap, HashMap},
    fs::File,
    io::{Read, Seek, SeekFrom},
    ops::Range,
    path::Path,
    sync::LazyLock,
};

use regex::Regex;
use serde_json::{Value, json};

use crate::support;

/// So many sessions are looked at.
pub const MOST: usize = 5;
/// The log is looked through from its end, so far back at most.
const LOOK_BACK: u64 = 2 << 30;
const CHUNK: u64 = 8 << 20;
/// Of a longer session its beginning and its end are read.
const HEAD_BYTES: u64 = 4 << 20;
const TAIL_BYTES: u64 = 60 << 20;
/// What a session in the report always has: so many lines of its beginning and of its end.
const HEAD_LINES: usize = 200;
const TAIL_LINES: usize = 2500;
/// The lines kept after an exception: the registers and the calls.
const AFTER_EXCEPTION: usize = 45;
/// Of warnings that differ in their numbers alone, so many are kept (a broken run can write one every frame).
const MOST_ALIKE: usize = 400;
const LONGEST_LINE: usize = 6000;
/// What begins a line that the report itself writes into a log.
pub const OURS: &str = "[report] ";

const STARTS: [&str; 3] = ["Play \u{2022} ", "Prepare Shaders \u{2022} ", "NVIDIA Shader Profile \u{2022} "];
const SAYS: &str = "[launcher] ";

#[derive(Debug, Default)]
pub struct Session {
    /// A start of the game, not a preparation of shaders.
    pub play: bool,
    pub text: String,
    /// What `crashes.log` has of it.
    pub crashes: Vec<String>,
}

/// How a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Closed,
    Crash,
    DeviceLost,
    Hang,
    Running,
    Refused,
}

impl End {
    pub fn name(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Crash => "crash",
            Self::DeviceLost => "device-lost",
            Self::Hang => "hang",
            Self::Running => "running",
            Self::Refused => "refused",
        }
    }
}

/// Where in `file` the lines begin that start something, newest first: at most `most` starts of the game, and what
/// came between them.
fn starts(file: &mut File, len: u64, most: usize) -> std::io::Result<Vec<(u64, usize)>> {
    let marks: Vec<Vec<u8>> = STARTS.iter().map(|what| format!("{SAYS}{what}").into_bytes()).collect();
    let longest = marks.iter().map(Vec::len).max().unwrap_or(0) as u64;
    let mut found: Vec<(u64, usize)> = Vec::new();
    let mut end = len;
    let mut bytes = Vec::new();
    while end > 0 && len - end < LOOK_BACK {
        let start = end.saturating_sub(CHUNK);
        // (One byte before it, to see that a line begins; some after it, for a mark on the seam.)
        let from = start.saturating_sub(1);
        file.seek(SeekFrom::Start(from))?;
        bytes.clear();
        file.take(end + longest - from).read_to_end(&mut bytes)?;
        let mut here = Vec::new();
        for at in bytes.iter().enumerate().filter(|(_, b)| **b == b'[').map(|(at, _)| at) {
            let place = from + at as u64;
            if place < start || place >= end || (place > 0 && (at == 0 || bytes[at - 1] != b'\n')) {
                continue;
            }
            if let Some(kind) = marks.iter().position(|mark| bytes[at..].starts_with(mark)) {
                here.push((place, kind));
            }
        }
        found.extend(here.into_iter().rev());
        if found.iter().filter(|(_, kind)| *kind == 0).count() >= most {
            break;
        }
        end = start;
    }
    let mut games = 0;
    found.retain(|(_, kind)| {
        games += usize::from(*kind == 0);
        games < most || (games == most && *kind == 0)
    });
    Ok(found)
}

fn read(file: &mut File, range: Range<u64>) -> std::io::Result<String> {
    let mut part = |range: Range<u64>| {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(range.start))?;
        file.take(range.end - range.start).read_to_end(&mut bytes)?;
        std::io::Result::Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    if range.end - range.start <= HEAD_BYTES + TAIL_BYTES {
        return part(range);
    }
    let left_out = range.end - range.start - HEAD_BYTES - TAIL_BYTES;
    let head = part(range.start..range.start + HEAD_BYTES)?;
    let tail = part(range.end - TAIL_BYTES..range.end)?;
    // (Whole lines on both sides.)
    let head = head.rsplit_once('\n').map_or("", |(whole, _)| whole);
    let tail = tail.split_once('\n').map_or("", |(_, whole)| whole);
    Ok(format!("{head}\n{OURS}{} MB of this session were too much to read\n{tail}", left_out >> 20))
}

/// The last sessions in the log at `path`, newest first, and the last preparation of shaders if no game was started
/// after it.
pub fn last(path: &Path) -> Vec<Session> {
    let look = || {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut end = len;
        let mut sessions = Vec::new();
        for (start, kind) in starts(&mut file, len, MOST)? {
            // (The profile's own runs say nothing of a game.)
            if kind == 0 || (kind == 1 && sessions.is_empty()) {
                sessions.push(Session { play: kind == 0, text: read(&mut file, start..end)?, ..Session::default() });
            }
            end = start;
        }
        std::io::Result::Ok(sessions)
    };
    look().unwrap_or_default()
}

/// The first time in `line` as the engines and the launcher write it (`2026-12-26T18:49:49.973253Z`), in seconds
/// since 1970.
pub fn time_in(line: &str) -> Option<u64> {
    let bytes = line.as_bytes();
    // (It is at the front of a line.)
    (0..bytes.len().saturating_sub(18).min(200)).find_map(|at| {
        let part = &bytes[at..at + 19];
        if !part.iter().zip(b"0000-00-00T00:00:00").all(|(have, want)| match want {
            b'0' => have.is_ascii_digit(),
            other => have == other,
        }) {
            return None;
        }
        let number = |range: Range<usize>| part[range].iter().fold(0u64, |sum, digit| sum * 10 + u64::from(digit - b'0'));
        let (year, month, day) = (number(0..4), number(5..7), number(8..10));
        (year >= 1970 && (1..=12).contains(&month) && (1..=31).contains(&day))
            .then(|| days(year, month, day) * 86400 + number(11..13) * 3600 + number(14..16) * 60 + number(17..19))
    })
}

/// Days since 1970 (Howard Hinnant's `days_from_civil`).
fn days(year: u64, month: u64, day: u64) -> u64 {
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year / 400, year % 400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// `seconds` since 1970 as `2026-12-26T18:49:49Z`.
pub fn stamp(seconds: u64) -> String {
    let days = seconds / 86400 + 719_468;
    let (era, of_era) = (days / 146_097, days % 146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

pub fn stamp_now() -> String {
    stamp(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs()))
}

/// What `rule` finds first in `text`: its first group.
fn first<'a>(rule: &Regex, text: &'a str) -> Option<&'a str> {
    rule.captures(text)?.get(1).map(|part| part.as_str())
}

macro_rules! rule {
    ($rule:expr) => {{
        static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new($rule).expect("a rule of ours"));
        &*RULE
    }};
}

impl Session {
    pub fn started(&self) -> Option<u64> {
        self.text.lines().find_map(time_in)
    }

    pub fn ended(&self) -> Option<u64> {
        self.text.lines().rev().find_map(time_in)
    }

    /// Whether `time` was in this session. A crash and a picture are written a little after the last line.
    pub fn holds(&self, time: u64) -> bool {
        match (self.started(), self.ended()) {
            (Some(started), Some(ended)) => (started..=ended + 60).contains(&time),
            _ => false,
        }
    }

    /// The launcher's own last word: how the start ended. What it said before that is about how it went.
    pub fn verdict(&self) -> Option<&str> {
        let mut said = self.text.lines().filter_map(|line| line.strip_prefix(SAYS));
        said.next();
        said.filter(|line| {
            ["Play", "Game stopped", "Benchmark finished", "Benchmark v2 finished", "Flicker test finished", "Operation canceled", "Prepare Shaders", "Shader"].iter().any(|word| line.starts_with(word))
                || line.contains("0x")
                || line.contains("graphics card stopped answering")
                || line.contains("cannot start")
                || line.contains("Unsupported GPU")
                || line.contains("ended")
                || line.contains("ran out of virtual memory")
                || line.contains("ran out of memory")
                || line.starts_with("Missing ")
        })
        .filter(|line| !NOTES.iter().any(|note| line.starts_with(note)))
        .last()
    }

    /// The code the game ended with, as the launcher noted it, or as its message names it.
    pub fn exit_code(&self) -> Option<u32> {
        let note = first(rule!(r"(?m)^\[launcher\] Ended \S+ with 0x([0-9A-Fa-f]{8})"), &self.text);
        let said = || first(rule!(r"0x([0-9A-Fa-f]{8})\b"), self.verdict()?);
        u32::from_str_radix(note.or_else(said)?, 16).ok()
    }

    /// Why the native version did not start. Up to 2.0.0-legacy the classic one ran then.
    pub fn native_refused(&self) -> Option<&str> {
        first(rule!(r"(?m)^\[std(?:out|err)\] engine\s+native: not used:[ \t]*(.*?)\r?$"), &self.text)
    }

    pub fn renderer(&self) -> Option<&'static str> {
        // (A log may have both: the native version that did not start, and the classic one of an older release.)
        let refused = self.native_refused().is_some() || self.text.contains("native: classic chosen by the player");
        if !refused && self.text.contains(" tequila_pc::") {
            Some(crate::config::ENGINE_NATIVE)
        } else if self.text.contains(" larp_gpu::") || self.text.contains(" larp_hle::") {
            Some(crate::config::ENGINE_CLASSIC)
        } else {
            None
        }
    }

    pub fn build(&self) -> Option<&str> {
        first(rule!(r"tequila_pc::start: this version: (\S+)"), &self.text)
            .or_else(|| first(rule!(r"TEQUILA-BUILD-ID:([0-9a-zA-Z.-]+)"), &self.text))
    }

    pub fn version(&self) -> Option<&str> {
        first(rule!(r#"tequila build version="([^"]+)""#), &self.text)
            .or_else(|| first(rule!(r"(?m)^\[launcher\] Launcher (\S+) "), &self.text))
    }

    /// The step of the guided check this start was, by its id.
    pub fn check_step(&self) -> Option<&str> {
        first(rule!(r"(?m)^\[launcher\] Problem check: (\S+)"), &self.text)
    }

    pub fn end(&self) -> End {
        let lost = self.text.contains("host GPU device removed") || self.text.contains("dxgi_removal_reason=0x8") || self.exit_code().is_some_and(|code| (0x887A_0005..=0x887A_0007).contains(&code));
        let Some(verdict) = self.verdict() else {
            // (The launcher was closed, or the game still runs.)
            return match () {
                _ if lost => End::DeviceLost,
                _ if self.faulted() => End::Crash,
                _ => End::Running,
            };
        };
        if lost || verdict.contains("graphics card stopped answering") {
            End::DeviceLost
        } else if verdict.contains("Hang Watchdog") || verdict == crate::native::STUCK {
            End::Hang
        } else if verdict.contains("cannot start") || verdict.contains("Unsupported GPU") || verdict.starts_with("Missing ") {
            End::Refused
        } else if self.faulted() {
            End::Crash
        } else if ["Play finished", "Prepare Shaders finished", "Shader translation finished", "Game stopped", "Benchmark finished", "Benchmark v2 finished", "Flicker test finished", "Operation canceled"].iter().any(|good| verdict.starts_with(good)) {
            End::Closed
        } else {
            End::Crash
        }
    }

    fn faulted(&self) -> bool {
        self.text.contains("larp: unhandled exception") || self.text.contains("panicked at ") || self.crashes.iter().any(|line| line.contains("unhandled exception"))
    }

    /// The names of the mods it had.
    pub fn mods(&self) -> Option<Vec<String>> {
        let rule = rule!(r"mod loaded mod_name=(\S.*?)(?: path=|\s*$)");
        let mods: Vec<String> = self.text.lines().filter_map(|line| first(rule, line)).map(plain_mod_name).collect();
        (!mods.is_empty() || self.text.contains("mods summary") || self.text.contains("mods: ")).then_some(mods)
    }

    /// What the log itself says of the PC and of the settings it ran with.
    pub fn facts(&self) -> BTreeMap<&'static str, Value> {
        let mut facts = BTreeMap::new();
        let text = &self.text;
        let mut put = |key, value: Option<Value>| {
            if let Some(value) = value {
                facts.insert(key, value);
            }
        };
        put("version", self.version().map(Into::into));
        put("renderer", self.renderer().map(Into::into));
        put("native_refused", self.renderer().map(|_| self.native_refused().is_some().into()));
        if let Some(card) = rule!(r"PC renderer: the card: (.+?), (\d+) MiB, driver ([\d.]+)").captures(text) {
            put("gpu", Some(card[1].into()));
            put("vram_mib", card[2].parse::<u64>().ok().map(Into::into));
            put("driver", driver_number(&card[3], &card[1]));
        } else if let Some(card) = rule!(r#"selected hardware adapter name="([^"]+)".*? vram_mib=(\d+)"#).captures(text) {
            put("gpu", Some(card[1].into()));
            put("vram_mib", card[2].parse::<u64>().ok().map(Into::into));
            put("driver", first(rule!(r"pipeline blobs: .*? umd=([\d.]+)"), text).and_then(|umd| driver_number(umd, &card[1])));
        }
        put("windows_build", first(rule!(r"tequila_pc::start: the PC: .*?Windows build (\d+)"), text).and_then(|n| n.parse::<u64>().ok()).map(Into::into));
        put("ram_gib", first(rule!(r"tequila_pc::start: the PC: .*?([\d.]+) GiB of memory"), text).and_then(|n| n.parse::<f64>().ok()).map(Into::into));
        put("upscaler", first(rule!(r"(?:tequila_pc::render::upscaler: upscaler: |upscaler=)\x22?(DLSS|FSR|XeSS|ANR)"), text).map(|name| name.to_ascii_lowercase().into()));
        let rays = if text.contains("ray tracing is off: nothing is built for rays") {
            Some(false)
        } else if text.contains("host ray tracing: on") || (self.renderer() == Some("native") && text.contains("everything is in place; the game begins")) {
            Some(true)
        } else {
            None
        };
        put("ray_tracing", rays.map(Into::into));
        put("hdr", first(rule!(r"tequila_pc::render::hdr: HDR: (on|off)\b"), text).map(|hdr| (hdr == "on").into()));
        put("mods", self.mods().map(Into::into));
        put("end", Some(self.end().name().into()));
        // The classic version names each option that is set.
        if let Some(list) = first(rule!(r"(?m)options set: (.*?)\r?$"), text) {
            for (key, value) in setting_facts(list.split(", ").filter_map(|part| part.split_once('='))) {
                facts.entry(key).or_insert(value);
            }
        }
        facts
    }
}

/// How the lines begin that the launcher writes about a start and that are no end of it.
const NOTES: [&str; 7] = ["Launcher ", "Ended ", "Problem check: ", "Warning: ", "Restored ", "The native game did not end", "The last run lost"];

pub fn plain_mod_name(name: &str) -> String {
    let name = name.trim_matches('"').to_ascii_lowercase();
    name.strip_suffix(".dll").or_else(|| name.strip_suffix(".asi")).unwrap_or(&name).to_owned()
}

/// NVIDIA's own number for a driver (`621.47` of `32.0.16.2147`). Other makers' numbers are not of that kind.
pub fn driver_number(raw: &str, card: &str) -> Option<Value> {
    if !card.to_ascii_lowercase().contains("nvidia") {
        return None;
    }
    let digits: String = raw.split('.').skip(2).enumerate().map(|(n, part)| if n == 0 { part.to_owned() } else { format!("{part:0>4}") }).collect();
    let last = digits.get(digits.len().checked_sub(5)?..)?;
    format!("{}.{}", &last[..3], &last[3..]).parse::<f64>().ok().map(Into::into)
}

/// The facts that settings say.
pub fn setting_facts<'a>(settings: impl Iterator<Item = (&'a str, &'a str)>) -> BTreeMap<&'static str, Value> {
    let mut facts = BTreeMap::new();
    for (key, value) in settings {
        let (key, value) = (key.trim(), value.trim().to_ascii_lowercase());
        let switch = match value.as_str() {
            "on" | "1" | "true" => Some(true),
            "off" | "0" | "false" => Some(false),
            _ => None,
        };
        let fact = match key {
            "ray_tracing" | "hdr" => switch.map(Value::from),
            "ray_reconstruction" => match value.as_str() {
                "force on" => Some(Value::from(true)),
                _ => switch.map(Value::from),
            },
            "beer_rr" => switch.map(Value::from),
            "upscaler" => matches!(value.as_str(), "dlss" | "fsr" | "xess" | "anr").then(|| json!(value)),
            "frame_generation" => match value.as_str() {
                "off" => Some(json!(1)),
                times => times.strip_suffix('x').and_then(|n| n.parse::<u64>().ok()).map(Value::from),
            },
            _ => None,
        };
        let name = match key {
            "ray_tracing" => "ray_tracing",
            "ray_reconstruction" => "ray_reconstruction",
            "beer_rr" => "max_ray_tracing",
            "hdr" => "hdr",
            "upscaler" => "upscaler",
            _ => "frame_generation",
        };
        if let Some(fact) = fact {
            facts.insert(name, fact);
        }
    }
    facts
}

/// The records of `crashes.log`, each with its time (`unix time <seconds>, process <id>` heads it).
pub fn crash_records(text: &str) -> Vec<(u64, Vec<String>)> {
    let mut records: Vec<(u64, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if let Some(time) = line.strip_prefix("unix time ").and_then(|rest| rest.split(',').next()?.trim().parse().ok()) {
            records.push((time, Vec::new()));
        }
        if let Some((_, lines)) = records.last_mut() {
            lines.push(line.to_owned());
        }
    }
    records
}

/// Gives each session the crash records of its time.
pub fn add_crashes(sessions: &mut [Session], records: &[(u64, Vec<String>)]) {
    for session in sessions {
        session.crashes = records.iter().filter(|(time, _)| session.holds(*time)).flat_map(|(_, lines)| lines.iter().cloned()).collect();
    }
}

fn cut(line: &str) -> std::borrow::Cow<'_, str> {
    match line.char_indices().nth(LONGEST_LINE) {
        Some((at, _)) => format!("{}{}", &line[..at], support::CUT_MARK).into(),
        None => line.into(),
    }
}

/// The session as the report has it: all of a short one; of a long one its beginning, its end, and from between them
/// every warning, error and exception and what the launcher said. Each gap is told.
pub fn condensed(session: &Session) -> String {
    let lines: Vec<&str> = session.text.lines().collect();
    let mut keep = vec![lines.len() <= HEAD_LINES + TAIL_LINES; lines.len()];
    let count = lines.len();
    let mut alike: HashMap<String, usize> = HashMap::new();
    let mut after = 0;
    for (n, line) in lines.iter().enumerate() {
        if keep[n] {
            continue;
        }
        if line.contains("larp: ") && line.contains(" exception ") {
            after = AFTER_EXCEPTION + 1;
        }
        let loud = support::level(line).is_some() && {
            let seen = alike.entry(support::shape(line)).or_default();
            *seen += 1;
            *seen <= MOST_ALIKE
        };
        keep[n] = n < HEAD_LINES || n + TAIL_LINES >= count || after > 0 || loud || line.starts_with(SAYS) || line.starts_with(OURS) || support::is_key_line(line);
        after = after.saturating_sub(1);
    }
    let mut out = String::new();
    let mut left_out = 0;
    let gap = |out: &mut String, left_out: &mut usize| {
        if *left_out > 0 {
            out.push_str(&format!("{OURS}{left_out} lines left out\n"));
            *left_out = 0;
        }
    };
    for (line, keep) in lines.iter().zip(keep) {
        if keep {
            gap(&mut out, &mut left_out);
            out.push_str(&cut(line));
            out.push('\n');
        } else {
            left_out += 1;
        }
    }
    gap(&mut out, &mut left_out);
    if !session.crashes.is_empty() {
        out.push_str(&format!("{OURS}from crashes.log\n"));
        for line in &session.crashes {
            out.push_str(&cut(line));
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAY: &str = "[launcher] Play \u{2022} D:\\Games\\tequila.exe\n";

    fn session(text: &str) -> Session {
        Session { play: true, text: format!("{PLAY}{text}"), ..Session::default() }
    }

    #[test]
    fn a_finished_benchmark_v2_is_a_closed_session_under_either_name() {
        for said in ["Benchmark v2 finished", "Flicker test finished"] {
            let session = Session { play: true, text: format!("[launcher] Play \u{2022} x\n[launcher] {said}\n"), ..Session::default() };
            assert_eq!((session.verdict(), session.end()), (Some(said), End::Closed));
        }
    }

    #[test]
    fn times_are_read_and_written_as_utc() {
        assert_eq!(time_in("[stdout] 2026-12-26T18:49:49.973253Z  WARN x"), Some(1_798_310_989));
        for seconds in [0, 951_782_400, 1_709_164_800, 1_798_310_989, 1_798_761_600] {
            assert_eq!(time_in(&stamp(seconds)), Some(seconds), "{}", stamp(seconds));
        }
        assert_eq!(stamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(time_in("no time 2026-12-26 here"), None);
        assert_eq!(time_in("2026-13-26T18:49:49Z"), None);
    }

    #[test]
    fn the_last_sessions_come_newest_first_from_a_log_of_any_length() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("launcher.log");
        assert!(last(&path).is_empty());
        let mut text = String::from("[stdout] of a start that is no longer there\n");
        for n in 0..9 {
            text += &format!("{PLAY}[stdout] game {n} \u{2022}\n[launcher] Play finished\n");
            // (Named within a line, it starts nothing.)
            text += "[stdout] he said [launcher] Play \u{2022} x\n";
            if n == 7 {
                text += "[launcher] Prepare Shaders \u{2022} D:\\tequila.exe\n[stdout] programs\n";
            }
        }
        std::fs::write(&path, &text).unwrap();
        let sessions = last(&path);
        assert_eq!(sessions.len(), MOST);
        for (n, session) in sessions.iter().enumerate() {
            assert!(session.play && session.text.starts_with(PLAY));
            assert!(session.text.contains(&format!("game {}", 8 - n)) && !session.text.contains("programs"), "{}", session.text);
        }
        // A preparation after the last game is the newest.
        std::fs::write(&path, text + "[launcher] Prepare Shaders \u{2022} D:\\tequila.exe\n[stdout] all\n[launcher] Prepare Shaders ended with exit code 1 (0x00000001)\n").unwrap();
        let sessions = last(&path);
        assert!(!sessions[0].play && sessions[0].end() == End::Crash);
        assert!(sessions[1].play && sessions.len() == MOST + 1);
    }

    #[test]
    fn a_start_on_the_seam_of_two_reads_is_found_once() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("launcher.log");
        for over in [0usize, 1, 5, 11, 12, 20, 40] {
            let mut bytes = b"[stdout] before\n".to_vec();
            bytes.extend(PLAY.as_bytes());
            bytes.extend(b"[stdout] ");
            // (The start is `CHUNK - over` before the end.)
            let from_mark = CHUNK as usize - over;
            let filler = from_mark - PLAY.len() - "[stdout] ".len() - 1;
            bytes.extend(std::iter::repeat_n(b'x', filler));
            bytes.push(b'\n');
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(last(&path).len(), 1, "{over}");
        }
    }

    #[test]
    fn how_a_session_ended_is_read_from_the_launchers_last_word() {
        for (text, end, code) in [
            ("[launcher] Play finished\n", End::Closed, None),
            ("[launcher] Game stopped\n", End::Closed, None),
            ("[launcher] Ended 2026-12-26T18:00:00Z with 0x00000000\n[launcher] Play finished\n", End::Closed, Some(0)),
            ("[stdout] 2026-12-26T18:00:00Z x\n", End::Running, None),
            ("[launcher] Crash (0xC0000005 inside game code): Check that\n", End::Crash, Some(0xC000_0005)),
            ("[launcher] Play ended with exit code -1073740791 (0xc0000409)\n", End::Crash, Some(0xC000_0409)),
            ("[launcher] DXGI_ERROR_DEVICE_HUNG 0x887A0006. Please keep\n", End::DeviceLost, Some(0x887A_0006)),
            ("[launcher] The graphics card stopped answering while the native version ran. Keep\n", End::DeviceLost, None),
            ("[launcher] 30-Second Hang Watchdog (0x80000003): First\n", End::Hang, Some(0x8000_0003)),
            ("[launcher] The native version cannot start: no room\n", End::Refused, None),
            ("[launcher] Unsupported GPU (exit 78): Your\n", End::Refused, None),
            ("[stderr] larp: unhandled exception 0xc0000005 at x.dll+0x1\n[launcher] Game stopped\n", End::Crash, None),
            ("[launcher] Warning: found 3 foreign file(s) in shader-replace\n[launcher] Launcher 0.7.2 (b) 2026-12-26T18:00:00Z\n", End::Running, None),
        ] {
            let session = session(text);
            assert_eq!(session.end(), end, "{text}");
            assert_eq!(session.exit_code(), code, "{text}");
        }
        assert_eq!(session(&format!("[launcher] {}\n", crate::native::STUCK)).end(), End::Hang);
    }

    #[test]
    fn the_facts_are_those_the_log_states() {
        let native = session(concat!(
            "[launcher] Launcher 0.7.2-marc.4 (dc78ab64e9e4-20261226125359) 2026-12-26T18:36:00Z\n",
            "[stdout] engine         native\n",
            "[stdout] 2026-12-26T18:37:07.214266Z  INFO tequila_pc::start: this version: 5c26910e7fea-20261226182043\n",
            "[stdout] 2026-12-26T07:24:07.665540Z  INFO tequila_pc::start: the PC: AMD RYZEN 7 9800X3D 8-CORE, 16 threads, 4700 MHz (2 sticks, 5600 MT/s); 31.2 GiB of memory, 12.2 free, 70.2 with the page file; Windows build 26300\n",
            "[stdout] 2026-12-26T07:24:08.270616Z  INFO tequila_pc::render::card: PC renderer: the card: NVIDIA GeForce RTX 4060, 7956 MiB, driver 32.0.16.2147; Can { model: 66 }\n",
            "[stdout] 2026-12-26T07:24:15.163979Z  INFO tequila_pc::render::upscaler: upscaler: DLSS, the engine draws 0.667 of the output's width and height\n",
            "[stdout] 2026-12-26T07:24:15.163979Z  INFO tequila_pc::mods: mod loaded mod_name=Worldsmith.dll path=C:\\a\\Worldsmith.dll\n",
            "[stdout] 2026-12-26T07:24:18.416659Z  INFO tequila_pc::render::hdr: HDR: off (the setting `hdr`)\n",
            "[stdout] 2026-12-26T07:24:18.416659Z  INFO tequila_pc::render::light: PC renderer: ray tracing is off: nothing is built for rays, and they find nothing\n",
        ));
        let facts = native.facts();
        for (key, value) in [
            ("version", json!("0.7.2-marc.4")),
            ("renderer", json!("native")),
            ("native_refused", json!(false)),
            ("gpu", json!("NVIDIA GeForce RTX 4060")),
            ("vram_mib", json!(7956)),
            ("driver", json!(621.47)),
            ("windows_build", json!(26300)),
            ("ram_gib", json!(31.2)),
            ("upscaler", json!("dlss")),
            ("mods", json!(["worldsmith"])),
            ("hdr", json!(false)),
            ("ray_tracing", json!(false)),
            ("end", json!("running")),
        ] {
            assert_eq!(facts.get(key), Some(&value), "{key}");
        }
        assert_eq!(native.build(), Some("5c26910e7fea-20261226182043"));
        let classic = session(concat!(
            "[stdout] engine         native: not used: the game ended while starting: exit code: 0x80000003\r\n",
            "[stderr] 2026-12-22T20:49:35.269182Z  INFO tequila: tequila build version=\"0.6.0-test.1\" build=\"TEQUILA-BUILD-ID:14e6d25729b8-20261222202315;\"\n",
            "[stdout] settings       D:\\settings.ini: 5 of 122 options set: hdr=off, upscaler=fsr, ray_reconstruction=on, beer_rr=off, frame_generation=4x\r\n",
            "[stderr] 2026-12-21T10:58:45.198461Z  INFO larp_gpu::host: host device: selected hardware adapter name=\"NVIDIA GeForce RTX 4060\" vendor=0x10de device=0x2808 vram_mib=7956 rdna2=false\n",
            "[stderr] 2026-12-21T10:58:52.197001Z  INFO larp_gpu::pipeline::blobs: pipeline blobs: this adapter's driver keys the pipelines kept on disk vendor=0x10de device=0x2808 umd=32.0.15.7216\n",
        ));
        let facts = classic.facts();
        for (key, value) in [
            ("version", json!("0.6.0-test.1")),
            ("renderer", json!("classic")),
            ("native_refused", json!(true)),
            ("driver", json!(572.16)),
            ("upscaler", json!("fsr")),
            ("ray_reconstruction", json!(true)),
            ("max_ray_tracing", json!(false)),
            ("frame_generation", json!(4)),
            ("hdr", json!(false)),
        ] {
            assert_eq!(facts.get(key), Some(&value), "{key}");
        }
        assert_eq!(classic.native_refused(), Some("the game ended while starting: exit code: 0x80000003"));
        // What is not known is not there.
        let empty = session("");
        assert_eq!(empty.facts().into_keys().collect::<Vec<_>>(), ["end"]);
    }

    #[test]
    fn a_crash_record_goes_to_the_session_of_its_time() {
        let records = crash_records("noise\nunix time 1798310990, process 1\nlarp: unhandled exception 0x80000003 at tequila.exe+0x56abfa5\n  #0 a\nunix time 1798399999, process 2\nother\n");
        assert_eq!(records.len(), 2);
        let mut sessions = [session("[stdout] 2026-12-26T18:49:00Z a\n[stdout] 2026-12-26T18:49:49Z b\n"), session("")];
        add_crashes(&mut sessions, &records);
        assert_eq!(sessions[0].crashes.len(), 3);
        assert_eq!(sessions[0].end(), End::Crash);
        assert!(sessions[1].crashes.is_empty());
        assert!(condensed(&sessions[0]).contains("[report] from crashes.log\nunix time 1798310990"));
    }

    #[test]
    fn a_long_session_keeps_its_ends_and_everything_loud_between_them() {
        let mut text = String::new();
        for n in 0..12_000 {
            text += &format!("[stdout] 2026-12-26T18:00:00.000000Z  INFO x: line {n}\n");
            if n == 5000 {
                text += "[stdout] 2026-12-26T18:00:00.000000Z  WARN x: once\n[stderr] larp: first-chance exception 0xc0000005 at a.dll+0x1\n  rax 0x1\n  #0  a.dll+0x1\n";
            }
            if n > 6000 && n < 8000 {
                text += "[stdout] 2026-12-26T18:00:00.000000Z  WARN x: each frame 12\n";
            }
        }
        let report = condensed(&session(&text));
        for part in ["line 0\n", "line 190\n", "line 11999\n", "WARN x: once", "rax 0x1", "#0  a.dll", "lines left out"] {
            assert!(report.contains(part), "{part}");
        }
        assert!(!report.contains("line 4000\n"));
        assert_eq!(report.matches("each frame").count(), MOST_ALIKE);
        // Nothing is lost unsaid.
        let told: usize = report.lines().filter_map(|l| l.strip_prefix(OURS)?.split(' ').next()?.parse::<usize>().ok()).sum();
        let kept = report.lines().filter(|l| !l.starts_with(OURS)).count();
        assert_eq!(told + kept, text.lines().count() + 1);
        let short = session("[stdout] a\n[stdout] b\n");
        assert_eq!(condensed(&short), short.text);
    }
}
