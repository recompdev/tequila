//! Reads long frames out of a log and tells whether they come at a steady pace.
//!
//! Two kinds of line count: `hitch: ... dt_ms=<n> <cause>_ms=<n> ...` and `long frame <n>: <ms> ms, ...; ... <cause> <ms> ms (...), ...`.
//! Lines in which a mod host says how long a mod took are summed up apart, see [`ModHitch`].

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read as _};
use std::path::Path;

use crate::json::{self, Value, obj};

/// Lines this close together tell of the same stall.
const SAME: f64 = 0.5;
const MIN_SPIKES: usize = 5;
const MAX_CV: f64 = 0.2;
/// A cause is named for a frame only if it took at least this share of it.
const SHARE: f64 = 0.25;
/// A longer line is read in pieces, so that a file without line ends cannot fill the memory.
const MAX_LINE: usize = 1 << 20;
/// The words the game logs when it starts.
const SESSION: &str = "the game's PC version, build ";
/// The logs of the hosts that time each mod's frames, relative to the game folder.
const HOST_LOGS: [&str; 4] = [
    "ViceHook.log",
    "native/ViceHook.log",
    "vise.log",
    "native/vise.log",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl Encoding {
    /// Going by the byte order mark at the start of a file, and how long that is.
    pub fn of(head: &[u8]) -> (Encoding, usize) {
        match head {
            [0xef, 0xbb, 0xbf, ..] => (Encoding::Utf8, 3),
            [0xff, 0xfe, ..] => (Encoding::Utf16Le, 2),
            [0xfe, 0xff, ..] => (Encoding::Utf16Be, 2),
            _ => (Encoding::Utf8, 0),
        }
    }
}

/// The lines of a log, one at a time, without their line ends. What cannot be decoded is replaced.
pub struct Lines<R> {
    reader: R,
    encoding: Encoding,
}

impl<R: BufRead> Lines<R> {
    /// The reader stands after any byte order mark.
    pub fn new(reader: R, encoding: Encoding) -> Self {
        Lines { reader, encoding }
    }

    fn utf8(&mut self) -> io::Result<Option<String>> {
        let mut bytes = Vec::new();
        let mut piece = (&mut self.reader).take(MAX_LINE as u64);
        if piece.read_until(b'\n', &mut bytes)? == 0 {
            return Ok(None);
        }
        while bytes.last().is_some_and(|&b| b == b'\n' || b == b'\r') {
            bytes.pop();
        }
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn utf16(&mut self) -> io::Result<Option<String>> {
        let mut units = Vec::new();
        let mut any = false;
        while units.len() < MAX_LINE / 2 {
            let mut pair = [0u8; 2];
            match self.reader.read_exact(&mut pair) {
                Ok(()) => {}
                // A half unit at the end is dropped.
                Err(why) if why.kind() == io::ErrorKind::UnexpectedEof => break,
                Err(why) => return Err(why),
            }
            any = true;
            let unit = if self.encoding == Encoding::Utf16Le {
                u16::from_le_bytes(pair)
            } else {
                u16::from_be_bytes(pair)
            };
            if unit == u16::from(b'\n') {
                break;
            }
            units.push(unit);
        }
        if units.last() == Some(&u16::from(b'\r')) {
            units.pop();
        }
        Ok(any.then(|| String::from_utf16_lossy(&units)))
    }
}

impl<R: BufRead> Iterator for Lines<R> {
    type Item = io::Result<String>;

    fn next(&mut self) -> Option<Self::Item> {
        match self.encoding {
            Encoding::Utf8 => self.utf8(),
            _ => self.utf16(),
        }
        .transpose()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub min_ms: f64,
    /// Seconds after the log's first time stamp that count as loading.
    pub skip_secs: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            min_ms: 100.0,
            skip_secs: 60.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Spike {
    /// Seconds since 1970, if the line has a time stamp.
    pub at: Option<f64>,
    pub ms: f64,
    pub cause: Option<(String, f64)>,
}

/// A mod that its host has timed as slow.
#[derive(Debug, Clone, PartialEq)]
pub struct ModHitch {
    pub name: String,
    /// Which kind of line told of it.
    pub source: &'static str,
    /// The longest time told.
    pub ms: f64,
    pub count: usize,
}

#[derive(Debug)]
pub struct Analysis {
    pub spikes: Vec<Spike>,
    /// From the whole log, loading included.
    pub mod_hitches: Vec<ModHitch>,
    pub skipped_loading: usize,
    /// Median and coefficient of variation of the gaps between spikes.
    pub interval: Option<(f64, f64)>,
    pub periodic: bool,
    /// The most frequent cause and in how many spikes it was.
    pub top_cause: Option<(String, usize)>,
}

fn strip_colours(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            out.push(c);
        }
    }
    out
}

/// The first `YYYY-MM-DDTHH:MM:SS[.f]` in the line.
fn stamp(line: &str) -> Option<f64> {
    let bytes = line.as_bytes();
    let shape = |w: &[u8]| {
        w.iter().zip(b"0000-00-00T00:00:00").all(|(&b, &s)| {
            if s == b'0' {
                b.is_ascii_digit()
            } else {
                b == s || (s == b'T' && b == b' ')
            }
        })
    };
    let at = bytes.windows(19).position(shape)?;
    let number = |from: usize, to: usize| line[at + from..at + to].parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    // Days since 1970 in the proleptic Gregorian calendar.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let seconds = days * 86_400 + number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)?;
    let fraction = line[at + 19..].strip_prefix('.').map_or(0.0, |rest| {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        format!("0.{digits}").parse().unwrap_or(0.0)
    });
    Some(seconds as f64 + fraction)
}

/// The largest `<name>_ms=<n>` field other than the frame itself.
fn field_cause(line: &str) -> Option<(String, f64)> {
    line.split_whitespace()
        .filter_map(|word| {
            let (key, value) = word.split_once('=')?;
            let name = key
                .strip_suffix("_ms")
                .filter(|n| *n != "dt" && *n != "unexplained")?;
            Some((name.to_owned(), value.parse::<f64>().ok()?))
        })
        .filter(|(_, ms)| *ms > 0.0)
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

/// The largest `<words> <ms> ms` part after the last `:` of a `long frame` line.
fn part_cause(parts: &str) -> Option<(String, f64)> {
    let parts = parts.rsplit_once(':').map_or("", |(_, p)| p);
    parts
        .split([',', ';'])
        // Time of other threads over a second, not part of this frame.
        .filter(|part| !part.contains("the driver's own threads worked"))
        .filter_map(|part| {
            let (before, _) = part.split_once(" ms")?;
            let (name, ms) = before.trim().rsplit_once(' ')?;
            Some((name.trim().to_owned(), ms.parse::<f64>().ok()?))
        })
        // Time that nothing accounts for is not a cause.
        .filter(|(name, _)| name != "unexplained")
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn spike(line: &str) -> Option<Spike> {
    if line.contains("hitch:")
        && let Some(ms) = line
            .split_whitespace()
            .find_map(|w| w.strip_prefix("dt_ms=")?.parse::<f64>().ok())
    {
        return Some(Spike {
            at: stamp(line),
            ms,
            cause: field_cause(line),
        });
    }
    let (before, rest) = line.split_once("long frame ")?;
    // (`the long frame 7, wait by wait` tells again of a frame already told of.)
    if before.ends_with("the ") {
        return None;
    }
    let (number, rest) = rest.split_once(": ")?;
    number.parse::<u64>().ok()?;
    let (ms, parts) = rest.split_once(" ms")?;
    Some(Spike {
        at: stamp(line),
        ms: ms.parse().ok()?,
        cause: part_cause(parts),
    })
}

/// `plugin <name> takes <ms> ms a frame (over 5 ms)`, of `ViceHook.log`.
fn plugin_time(line: &str) -> Option<(&str, f64)> {
    let (before, _) = line.split_once(" ms a frame (over ")?;
    let (before, ms) = before.rsplit_once(" takes ")?;
    let (_, name) = before.split_once("plugin ")?;
    Some((name, ms.parse().ok()?))
}

/// `[Kerosene] addon <name>: tick|init took <ms> ms (limit 5 ms)`, of `ViceHook.log`.
fn addon_time(line: &str) -> Option<(&str, f64)> {
    let (_, rest) = line.split_once("[Kerosene] addon ")?;
    let (name, rest) = rest.split_once(": ")?;
    let rest = rest
        .strip_prefix("tick took ")
        .or_else(|| rest.strip_prefix("init took "))?;
    let (ms, _) = rest.split_once(" ms (limit ")?;
    Some((name, ms.parse().ok()?))
}

/// `[WARN] perf hitch: <sev> <us>us top <name> <us>us, ...`, of `vise.log`. The first one listed is blamed only if it took at least
/// half of the total.
fn perf_time(line: &str) -> Option<(&str, f64)> {
    let (_, rest) = line.split_once("perf hitch: ")?;
    let (head, top) = rest.split_once(" top ")?;
    let micros = |word: &str| word.strip_suffix("us")?.parse::<f64>().ok();
    let total = micros(head.split_whitespace().last()?)?;
    let (name, took) = top.split(',').next()?.trim().rsplit_once(' ')?;
    let took = micros(took)?;
    (took * 2.0 >= total).then_some((name, took / 1000.0))
}

type Timed = BTreeMap<(&'static str, String), (f64, usize)>;

/// Notes a line in which a host says how long a mod took.
fn note_mod(found: &mut Timed, line: &str) {
    let timed = plugin_time(line)
        .map(|t| ("vicehook-plugin", t))
        .or_else(|| addon_time(line).map(|t| ("kerosene-addon", t)))
        .or_else(|| perf_time(line).map(|t| ("vise-perf", t)));
    let Some((source, (name, ms))) = timed else {
        return;
    };
    let name = name.trim();
    // `vise-*` are the host's own parts, not mods of the user's.
    let host = name.to_ascii_lowercase().starts_with("vise-");
    if name.is_empty() || host || !ms.is_finite() {
        return;
    }
    let entry = found.entry((source, name.to_owned())).or_default();
    entry.0 = entry.0.max(ms);
    entry.1 += 1;
}

/// The slowest first.
fn slowest(found: Timed) -> Vec<ModHitch> {
    let mut out: Vec<ModHitch> = found
        .into_iter()
        .map(|((source, name), (ms, count))| ModHitch {
            name,
            source,
            ms,
            count,
        })
        .collect();
    out.sort_by(|a, b| b.ms.total_cmp(&a.ms));
    out
}

impl ModHitch {
    fn to_json(&self, source: &str) -> Value {
        obj([
            ("name", json::str(&self.name)),
            ("source", json::str(source)),
            ("ms", Value::Float((self.ms * 1000.0).round() / 1000.0)),
            ("count", Value::Int(self.count as i64)),
        ])
    }
}

/// The slow mods the hosts measured, each entry naming the log it came from, and why any log could not be read.
pub fn host_mod_hitches(root: &Path) -> (Value, Vec<String>) {
    let (mut found, mut warnings) = (Vec::new(), Vec::new());
    for name in HOST_LOGS {
        let log = root.join(name);
        if !log.is_file() {
            continue;
        }
        match analyse_file(&log, Options::default()) {
            Ok(analysis) => found.extend(analysis.mod_hitches.iter().map(|m| m.to_json(name))),
            Err(why) => warnings.push(format!("cannot read {name}: {why}")),
        }
    }
    (Value::Arr(found), warnings)
}
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

/// What is gathered line by line.
#[derive(Default)]
struct Gathered {
    first: Option<f64>,
    spikes: Vec<Spike>,
    skipped_loading: usize,
    mods: Timed,
}

impl Gathered {
    fn line(&mut self, line: &str, options: Options) {
        let line = strip_colours(line);
        note_mod(&mut self.mods, &line);
        // Every start of the game has its own loading.
        if line.contains(SESSION) {
            self.first = None;
        }
        self.first = self.first.or_else(|| stamp(&line));
        let Some(mut found) = spike(&line).filter(|s| s.ms.is_finite() && s.ms > options.min_ms)
        else {
            return;
        };
        if found
            .at
            .zip(self.first)
            .is_some_and(|(at, first)| at - first < options.skip_secs)
        {
            self.skipped_loading += 1;
            return;
        }
        found.cause = found.cause.filter(|(_, ms)| *ms >= found.ms * SHARE);
        if let Some(last) = self.spikes.last_mut()
            && last
                .at
                .zip(found.at)
                .is_some_and(|(a, b)| (b - a).abs() < SAME)
        {
            last.ms = last.ms.max(found.ms);
            last.cause = last.cause.take().or(found.cause);
            return;
        }
        self.spikes.push(found);
    }

    fn finish(self) -> Analysis {
        analysis(self.spikes, self.skipped_loading, slowest(self.mods))
    }
}

#[cfg(test)]
pub fn analyse(log: &str, options: Options) -> Analysis {
    let mut gathered = Gathered::default();
    log.lines().for_each(|line| gathered.line(line, options));
    gathered.finish()
}

/// The long frames of a log file, read line by line.
pub fn analyse_file(path: &Path, options: Options) -> io::Result<Analysis> {
    let mut reader = BufReader::new(std::fs::File::open(path)?);
    let (encoding, mark) = Encoding::of(reader.fill_buf()?);
    reader.consume(mark);
    let mut gathered = Gathered::default();
    for line in Lines::new(reader, encoding) {
        gathered.line(&line?, options);
    }
    Ok(gathered.finish())
}

fn analysis(spikes: Vec<Spike>, skipped_loading: usize, mod_hitches: Vec<ModHitch>) -> Analysis {
    // A log may hold several starts; gaps that run backwards are not gaps.
    let gaps: Vec<f64> = spikes
        .windows(2)
        .filter_map(|w| Some(w[1].at? - w[0].at?))
        .filter(|g| *g > 0.0)
        .collect();
    let interval = (!gaps.is_empty()).then(|| {
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        let variance = gaps.iter().map(|g| (g - mean).powi(2)).sum::<f64>() / gaps.len() as f64;
        (median(&gaps), variance.sqrt() / mean)
    });
    let periodic = gaps.len() + 1 >= MIN_SPIKES && interval.is_some_and(|(_, cv)| cv <= MAX_CV);
    let mut causes: BTreeMap<&str, usize> = BTreeMap::new();
    for (name, _) in spikes.iter().filter_map(|s| s.cause.as_ref()) {
        *causes.entry(name).or_default() += 1;
    }
    let top_cause = causes
        .into_iter()
        .max_by_key(|&(name, n)| (n, std::cmp::Reverse(name)))
        .map(|(name, n)| (name.to_owned(), n));
    Analysis {
        spikes,
        mod_hitches,
        skipped_loading,
        interval,
        periodic,
        top_cause,
    }
}

impl Analysis {
    pub fn text(&self, options: Options) -> String {
        if self.spikes.is_empty() {
            return format!(
                "No frames over {} ms after loading ({} during loading).\n",
                options.min_ms, self.skipped_loading
            );
        }
        let worst = self.spikes.iter().map(|s| s.ms).fold(0.0, f64::max);
        let mut out = format!(
            "{} frames over {} ms after loading ({} during loading), the worst {worst:.1} ms.\n",
            self.spikes.len(),
            options.min_ms,
            self.skipped_loading
        );
        out.push_str(&match self.interval {
            Some((median, cv)) if self.periodic => format!(
                "Periodic: one every {median:.2} s (variation {:.0}%).\n",
                cv * 100.0
            ),
            Some(_) => "No steady cadence.\n".to_owned(),
            None => "Too few time stamps to tell a cadence.\n".to_owned(),
        });
        out.push_str(&match &self.top_cause {
            Some((name, n)) => format!(
                "Top cause: {name}, in {n} of {} frames.\n",
                self.spikes.len()
            ),
            None => "No cause is named for a large share of these frames.\n".to_owned(),
        });
        out
    }

    pub fn to_json(&self) -> Value {
        let number = |n: f64| Value::Float((n * 1000.0).round() / 1000.0);
        let mods = self.mod_hitches.iter().map(|m| m.to_json(m.source));
        obj([
            ("mod_hitches", Value::Arr(mods.collect())),
            ("spikes", Value::Int(self.spikes.len() as i64)),
            ("skipped_loading", Value::Int(self.skipped_loading as i64)),
            (
                "worst_ms",
                number(self.spikes.iter().map(|s| s.ms).fold(0.0, f64::max)),
            ),
            ("periodic", Value::Bool(self.periodic)),
            (
                "median_interval_s",
                self.interval.map_or(Value::Null, |(m, _)| number(m)),
            ),
            (
                "cv",
                self.interval.map_or(Value::Null, |(_, cv)| number(cv)),
            ),
            (
                "top_cause",
                self.top_cause
                    .as_ref()
                    .map_or(Value::Null, |(n, _)| json::str(n)),
            ),
            (
                "top_cause_frames",
                Value::Int(self.top_cause.as_ref().map_or(0, |(_, n)| *n as i64)),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOT: &str = "2026-01-31T23:59:00.000000Z  INFO boot: started\n";

    /// A hitch line so many seconds after the boot line (from 23:59:00, over midnight and a month's end).
    fn hitch(after: u32, ms: f64) -> String {
        let t = 23 * 3600 + 59 * 60 + after;
        let (date, t) = if t >= 86_400 {
            ("2026-02-01", t - 86_400)
        } else {
            ("2026-01-31", t)
        };
        format!(
            "[stderr] {date}T{:02}:{:02}:{:02}.000000Z  WARN host: hitch: frame interval exceeded threshold dt_ms={ms:.1} present_ms=1.0 pso_wait_ms={:.1} draws=5\n",
            t / 3600,
            t / 60 % 60,
            t % 60,
            ms * 0.8
        )
    }

    fn log(times: &[u32]) -> String {
        BOOT.to_owned() + &times.iter().map(|&t| hitch(t, 180.0)).collect::<String>()
    }

    #[test]
    fn a_five_second_beat_is_found() {
        let found = analyse(&log(&[70, 75, 80, 85, 90, 95]), Options::default());
        assert!(found.periodic);
        assert_eq!(found.interval.unwrap().0, 5.0);
        assert_eq!(found.top_cause, Some(("pso_wait".to_owned(), 6)));
    }

    #[test]
    fn random_spikes_are_not_periodic() {
        let found = analyse(&log(&[70, 72, 90, 93, 140, 141]), Options::default());
        assert_eq!(found.spikes.len(), 6);
        assert!(!found.periodic);
        assert!(
            !analyse(&log(&[70, 75, 80, 85]), Options::default()).periodic,
            "four spikes are too few"
        );
    }

    #[test]
    fn loading_and_short_frames_are_left_out() {
        let text = log(&[5, 10, 15]) + &hitch(100, 60.0);
        let found = analyse(&text, Options::default());
        assert!(found.spikes.is_empty());
        assert_eq!(found.skipped_loading, 3);
        assert!(
            analyse(BOOT, Options::default())
                .text(Options::default())
                .starts_with("No frames")
        );
    }

    fn hitch_of(name: &str, source: &'static str, ms: f64, count: usize) -> ModHitch {
        ModHitch {
            name: name.to_owned(),
            source,
            ms,
            count,
        }
    }

    #[test]
    fn slow_plugins_and_addons_are_named() {
        let text = "[WARN] plugin Speedo Meter takes 7.5 ms a frame (over 5 ms)\n\
                    [WARN] plugin Speedo Meter takes 9.0 ms a frame (over 5 ms)\n\
                    [Kerosene] addon radar: tick took 6.5 ms (limit 5 ms)\n\
                    \u{1b}[33m[Kerosene] addon menu: init took 12 ms (limit 5 ms)\u{1b}[0m\n";
        assert_eq!(
            analyse(text, Options::default()).mod_hitches,
            [
                hitch_of("menu", "kerosene-addon", 12.0, 1),
                hitch_of("Speedo Meter", "vicehook-plugin", 9.0, 2),
                hitch_of("radar", "kerosene-addon", 6.5, 1),
            ]
        );
        let json = analyse(text, Options::default()).to_json();
        assert!(json.get("mod_hitches").is_some());
    }

    #[test]
    fn vise_blames_the_top_entry_only_from_half() {
        let text = "[WARN] perf hitch: bad 20000us top traffic 10000us, hud 2000us\n\
                    [WARN] perf hitch: bad 20000us top hud 9999us, traffic 100us\n";
        assert_eq!(
            analyse(text, Options::default()).mod_hitches,
            [hitch_of("traffic", "vise-perf", 10.0, 1)]
        );
    }

    #[test]
    fn the_drivers_threads_are_not_a_cause() {
        let line = "long frame 5: 340.0 ms, usual 16.0; the longest of each kind: waits 100.0 ms (1); the driver's own threads worked 900.0 ms a second lately\n";
        let found = analyse(line, Options::default());
        assert_eq!(found.top_cause, Some(("waits".to_owned(), 1)));
    }

    #[test]
    fn long_frame_lines_colours_and_repeats() {
        let line = "\u{1b}[33mlong frame 5: 340.0 ms, usual 16.0; the longest of each kind: compiling programs 300.0 ms (2), waits 4.0 ms (1)\u{1b}[0m\n";
        let text = format!("{line}the long frame 5, wait by wait: 340.0 ms, usual 16.0;\n");
        let found = analyse(&text, Options::default());
        assert_eq!(found.spikes.len(), 1);
        assert_eq!(found.top_cause, Some(("compiling programs".to_owned(), 1)));
        let twice = BOOT.to_owned() + &hitch(70, 150.0) + &hitch(70, 190.0);
        assert_eq!(analyse(&twice, Options::default()).spikes.len(), 1);
    }

    #[test]
    fn unexplained_is_no_cause() {
        let line = "long frame 5: 340.0 ms, usual 16.0; the longest of each kind: waits 100.0 ms (1), unexplained 200.0 ms\n";
        let found = analyse(line, Options::default());
        assert_eq!(found.top_cause, Some(("waits".to_owned(), 1)));
    }

    #[test]
    fn the_hosts_own_parts_are_not_mods() {
        let text = "[WARN] perf hitch: bad 20000us top vise-menu 15000us\n\
                    [WARN] plugin vise-vfs takes 9.0 ms a frame (over 5 ms)\n";
        assert!(analyse(text, Options::default()).mod_hitches.is_empty());
    }

    #[test]
    fn a_new_start_has_its_own_loading() {
        let again = "2026-02-01T00:10:00.000000Z  INFO the game's PC version, build x\n";
        let late = "2026-02-01T00:10:05.000000Z  WARN host: hitch: slow dt_ms=180.0\n";
        let text = log(&[70]) + again + late;
        let found = analyse(&text, Options::default());
        assert_eq!((found.spikes.len(), found.skipped_loading), (1, 1));
    }

    #[test]
    fn utf16_and_marked_files_are_read() {
        let text = log(&[70, 75]);
        let units = |big: bool| -> Vec<u8> {
            std::iter::once(0xfeff_u16)
                .chain(text.encode_utf16())
                .flat_map(|u| {
                    if big {
                        u.to_be_bytes()
                    } else {
                        u.to_le_bytes()
                    }
                })
                .collect()
        };
        let marked = [&[0xef, 0xbb, 0xbf][..], text.as_bytes()].concat();
        for (i, data) in [units(false), units(true), marked].iter().enumerate() {
            let path =
                std::env::temp_dir().join(format!("tq-hitch-{i}-{}.log", std::process::id()));
            std::fs::write(&path, data).unwrap();
            let found = analyse_file(&path, Options::default());
            let _ = std::fs::remove_file(&path);
            assert_eq!(found.unwrap().spikes.len(), 2, "{i}");
        }
    }
}
