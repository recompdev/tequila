//! Support bundle: one anonymized text report a tester can paste when asking
//! for help (version, hardware, launcher settings, `LARP_*` values and the end
//! last game session: its key lines, each warning and error once with a count,
//! and the end of the log without the periodic counters). The user folder and name become `<USER>`, other
//! personal paths are cut down to their file name, and anything that looks
//! like a token, webhook or password is replaced by `<REDACTED>`.

use std::{fmt::Write as _, fs, path::Path};

use anyhow::{Context, Result};

use crate::{config::Config, hardware::Hardware, native};

pub const LOG_TAIL_LINES: usize = 300;
/// How much of the end of `launcher.log` is read (it holds many sessions).
const LOG_READ_BYTES: usize = 24 << 20;
/// A line whose shape repeats this often in the session is a periodic counter:
/// it is left out of the tail (its count is in the summary).
const PERIODIC: usize = 10;
/// The most distinct warnings and errors listed.
const MOST_WARNINGS: usize = 80;
/// The most key lines (settings changes and the like) listed.
const MOST_KEY_LINES: usize = 120;
/// The most lines at the end of each native log, and of the list of what its pack lacks.
/// (`launcher.log` has the last native game's lines too.)
const NATIVE_TAIL_LINES: usize = 100;
/// The most native logs, newest first.
const MOST_NATIVE_LOGS: usize = 4;
/// Lines longer than this are cut in the summary.
const LINE_CUT: usize = 400;
/// What ends a line that was cut.
pub(crate) const CUT_MARK: &str = " [...]";
const SESSION_START: &str = "[launcher] Play \u{2022} ";
const KEY_MARKERS: &[&str] = &[
    "[launcher] ",
    "tequila build version",
    "options set:",
    "host device: selected hardware adapter",
    "settings       menu:",
    "thread policy:",
    "HDR mode:",
    "DLSS: NGX core",
    "frame generation by",
    "neural rendering:",
    "panicked",
    "crash",
    "device removed",
    "exit code",
    "mods:",
    "mod loaded",
    "mod failed",
    "mod left to",
    // The native version's.
    "this version:",
    "the PC: ",
    "PC renderer: the card:",
    "recording threads:",
    "threads: the processors",
    "upscaler: ",
    "frame generation: ",
    "HDR: ",
    "Reflex: low latency",
    "settings: ",
    "the game begins",
];
const REDACTED: &str = "<REDACTED>";
const SECRET_WORDS: &[&str] = &[
    "token", "secret", "password", "passwd", "pwd", "webhook", "apikey", "api_key", "auth",
    "cookie", "session", "bearer", "private",
];

/// Names that say nothing about who the player is, and are words of our own logs: only the folder is hidden then.
const NOBODY: &[&str] = &[
    "user", "users", "admin", "administrator", "owner", "guest", "default", "public", "player", "gamer", "game", "home",
    "pc", "test", "windows", "native", "classic", "tequila", "launcher",
];

/// Replaces the user's identity and secrets in `text`.
#[derive(Clone)]
pub struct Anonymizer {
    /// Lower-cased folders and what stands for each, with `\\` between their parts, the longest first.
    folders: Vec<(Vec<char>, &'static str)>,
    /// Lower-cased names and what stands for each, replaced as whole words.
    names: Vec<(Vec<char>, &'static str)>,
    /// Whether paths that are in none of these folders are cut down to their last part.
    pub(crate) short_paths: bool,
}

impl Anonymizer {
    pub fn from_env() -> Self {
        let var = |key| std::env::var(key).ok().filter(|v| !v.trim().is_empty());
        let profile = var("USERPROFILE").or_else(|| var("HOME"));
        let name = var("USERNAME").or_else(|| var("USER"));
        let mut made = Self::new(profile.as_deref(), name.as_deref());
        if let Some(pc) = var("COMPUTERNAME") {
            made.add_name(&pc, "<PC>");
        }
        made
    }

    pub fn new(profile: Option<&str>, name: Option<&str>) -> Self {
        let mut made = Self { folders: Vec::new(), names: Vec::new(), short_paths: false };
        if let Some(profile) = profile {
            made.add_folder(profile, "<USER>");
            // (The folder need not be called as the account is.)
            made.add_name(profile.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default(), "<USER>");
        }
        made.add_name(name.unwrap_or_default(), "<USER>");
        made
    }

    /// Hides `folder` as `with`: in a report the player's own folders are not needed, only what lies in them.
    pub(crate) fn add_folder(&mut self, folder: &str, with: &'static str) {
        let back = folder.trim_end_matches(['\\', '/']).replace('/', "\\");
        // (A text that was cleaned before has the profile's folder in it as `<USER>`.)
        for path in [self.clean_folders(&back), back] {
            let path = folded(&path);
            if path.len() > 3 && path.contains(&'\\') && !self.folders.iter().any(|(known, _)| *known == path) {
                self.folders.push((path, with));
            }
        }
        self.folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
    }

    fn clean_folders(&self, line: &str) -> String {
        self.folders.iter().fold(line.to_owned(), |line, (folder, with)| replace_matches(&line, folder, with, ends_part))
    }

    pub(crate) fn add_name(&mut self, name: &str, with: &'static str) {
        let name = name.trim();
        let folded = folded(name);
        if name.chars().count() < 2
            || name.contains(':')
            || NOBODY.iter().any(|nobody| name.eq_ignore_ascii_case(nobody))
            || self.names.iter().any(|(known, _)| *known == folded)
        {
            return;
        }
        self.names.push((folded, with));
    }

    pub fn clean(&self, text: &str) -> String {
        text.lines()
            .map(|line| self.clean_line(line))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn clean_line(&self, line: &str) -> String {
        let mut out = self.clean_folders(&without_cut_path(line));
        for (name, with) in &self.names {
            out = replace_matches(&out, name, with, |after| !after.is_some_and(is_word));
        }
        out = redact_ids(&out);
        if self.short_paths {
            out = short_paths(&out);
        }
        redact_secrets(&out)
    }
}

/// A line that was cut within a path would keep a part of a name, which nothing finds any more: that path goes.
fn without_cut_path(line: &str) -> std::borrow::Cow<'_, str> {
    use std::sync::LazyLock;

    use regex::Regex;
    static CUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\b[a-z]:[\\/][^:*?"<>|]*( \[\.\.\.\])$"#).expect("a rule of ours"));
    if line.ends_with(CUT_MARK) { CUT.replace(line, "<path>${1}") } else { line.into() }
}

fn folded(text: &str) -> Vec<char> {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// (A name can stand in a longer one, as in `jane-PC` or `jane.txt`: only letters and digits make it another word.)
fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// Whether a folder's name can end before `after`: not where a longer name goes on (`C:\\Users\\Al` in `C:\\Users\\Alex`).
fn ends_part(after: Option<char>) -> bool {
    !after.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

/// Where `needle` (lower case) ends in `text`, if `text` begins with it in whatever case. A `\\` in it is any number of
/// separators of either kind: a path in JSON has two of each.
fn end_of(text: &str, needle: &[char]) -> Option<usize> {
    let mut wanted = needle.iter().copied();
    let mut next = wanted.next();
    let mut chars = text.char_indices().peekable();
    while let Some(want) = next {
        let (at, c) = chars.next()?;
        if want == '\\' {
            if !matches!(c, '\\' | '/') {
                return None;
            }
            while chars.next_if(|(_, c)| matches!(c, '\\' | '/')).is_some() {}
        } else {
            // (One letter can be two in lower case: the Turkish \u{130}.)
            for lower in c.to_lowercase() {
                if next != Some(lower) {
                    return None;
                }
                next = wanted.next();
            }
            if next.is_none() {
                return Some(at + c.len_utf8());
            }
            continue;
        }
        next = wanted.next();
    }
    Some(chars.peek().map_or(text.len(), |(at, _)| *at))
}

/// `text` with each `needle` that begins a word replaced, where `ends` says that it ends there too.
fn replace_matches(text: &str, needle: &[char], with: &str, ends: impl Fn(Option<char>) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let (mut last, mut before) = (0, None);
    for (at, c) in text.char_indices() {
        if at >= last
            && !before.is_some_and(is_word)
            && let Some(len) = end_of(&text[at..], needle)
            && ends(text[at + len..].chars().next())
        {
            out.push_str(&text[last..at]);
            out.push_str(with);
            last = at + len;
        }
        before = Some(c);
    }
    out.push_str(&text[last..]);
    out
}

/// What names a person or a single device wherever it stands: other profiles' folders, mail addresses, serial numbers and
/// the like in the paths of devices, network addresses, and ids of cards and accounts.
fn redact_ids(line: &str) -> String {
    use std::sync::LazyLock;

    use regex::Regex;
    static RULES: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            // A profile's folder: up to the next separator, or up to a space where none follows.
            (r#"(?i)\b([a-z]:[\\/]+users[\\/]+)[^\\/:*?"<>|]+([\\/])"#, "${1}<USER>${2}"),
            (r#"(?i)\b([a-z]:[\\/]+users[\\/]+)[^\\/:*?"<>|\s]+"#, "${1}<USER>"),
            (r#"(^|[\s"'=(])(/home/|/Users/)[^/:"\s]+"#, "${1}${2}<USER>"),
            // (Linux folders as Wine shows them, and its drives.)
            (r#"(?i)((?:^|[\s"'=(]|\b[a-z]:)[\\/]+(?:home|run[\\/]+media)[\\/]+)[^\\/:"<\s]+"#, "${1}<USER>"),
            (r"(?i)\b[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}\b", "<EMAIL>"),
            // `\\?\hid#vid_054c&pid_0ce6#<the one device>#{<its class>}`
            (r"(?i)((?:hid|usb|bthenum|bthledevice|swd|pci)[#\\][^#\\\s]+[#\\])[^#\\\s]+", "${1}<ID>"),
            (r"(?i)\b[0-9a-f]{2}(?:[:-][0-9a-f]{2}){5}\b", "<ID>"),
            (r"(?i)\bGPU-[0-9a-f]{8}-[0-9a-f-]{20,}", "<ID>"),
            (r"\b(?:192\.168|172\.(?:1[6-9]|2\d|3[01]))\.\d{1,3}\.\d{1,3}\b", "<IP>"),
            (r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}(:\d{2,5})\b", "<IP>${1}"),
            (r"(?i)(`xbox\.id`, value: `)[^`]*", "${1}<ID>"),
            (r#"(?i)\b(serial(?:[ _-]?(?:number|no))?|gamer_?tag|xuid|machine_?guid|hwid)("?\s*[:=]\s*"?)[^\s",;}]+"#, "${1}${2}<ID>"),
        ]
        .map(|(rule, with)| (Regex::new(rule).expect("a rule of ours"), with))
        .into()
    });
    let mut out = std::borrow::Cow::Borrowed(line);
    for (rule, with) in RULES.iter() {
        if let std::borrow::Cow::Owned(new) = rule.replace_all(&out, *with) {
            out = new.into();
        }
    }
    out.into_owned()
}

/// Of a path on any drive only the last part is kept, but where every PC has the same folders.
fn short_paths(line: &str) -> String {
    use std::sync::LazyLock;

    use regex::{Captures, Regex};
    static PATHS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)\b[a-z]:[\\/]+((?:[^\\/:*?"<>|]+[\\/]+)+)"#).expect("a rule of ours"));
    PATHS
        .replace_all(line, |found: &Captures| {
            let first = found[1].split(['\\', '/']).next().unwrap_or_default().to_ascii_lowercase();
            let same = ["windows", "program files", "program files (x86)", "programdata", "users", "home", "run"].contains(&first.as_str());
            if same { found[0].to_owned() } else { "<path>\\".to_owned() }
        })
        .into_owned()
}

fn looks_secret(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|word| key.contains(word))
}

/// Redacts webhook URLs, `Bearer` values and `key=value` / `"key": "value"`
/// pairs whose key names a secret.
fn redact_secrets(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if ["/api/webhooks/", "/webhooks/", "hooks.slack.com"]
        .iter()
        .any(|m| lower.contains(m))
    {
        return format!("{REDACTED} (line with a webhook URL removed)");
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(pos) = rest.find(['=', ':']) {
        let (head, tail) = rest.split_at(pos);
        let sep = &tail[..1];
        let after = &tail[1..];
        let key = head
            .trim_end_matches(['"', '\''])
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .next()
            .unwrap_or("");
        out.push_str(head);
        out.push_str(sep);
        // `C:\...` drive letters and `https://` are not key/value pairs.
        let is_pair = !key.is_empty() && !after.starts_with("//") && !after.starts_with('\\');
        if is_pair && looks_secret(key.trim_matches('"')) {
            let trimmed = after.trim_start();
            let skipped = after.len() - trimmed.len();
            let value_len = if let Some(inner) = trimmed.strip_prefix('"') {
                inner.find('"').map_or(trimmed.len(), |end| end + 2)
            } else {
                // `Authorization: Bearer <token>` hides the scheme and the token.
                let scheme = if trimmed.to_ascii_lowercase().starts_with("bearer ") {
                    "bearer ".len()
                } else {
                    0
                };
                scheme
                    + trimmed[scheme..]
                            .find(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '}')
                        .unwrap_or(trimmed.len() - scheme)
            };
            if value_len > 0 {
                out.push_str(&after[..skipped]);
                out.push_str(REDACTED);
                rest = &trimmed[value_len..];
                continue;
            }
        }
        rest = after;
    }
    out.push_str(rest);
    redact_bearer(&out)
}

fn redact_bearer(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    match lower.find("bearer ") {
        Some(at) => {
            let start = at + "bearer ".len();
            let end = line[start..]
                .find(char::is_whitespace)
                .map_or(line.len(), |e| start + e);
            format!("{}{REDACTED}{}", &line[..start], &line[end..])
        }
        None => line.to_owned(),
    }
}

fn read_end(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    // Only the end matters; logs can grow large over many sessions.
    let start = bytes.len().saturating_sub(LOG_READ_BYTES);
    let text = String::from_utf8_lossy(&bytes[start..]);
    // Start on a whole line.
    let text = match (start > 0, text.find('\n')) {
        (true, Some(at)) => &text[at + 1..],
        _ => &text[..],
    };
    Some(text.to_owned())
}

/// The last game session in `log`: from its last `Play` line, or all of it.
pub fn last_session(log: &str) -> &str {
    match log.rfind(SESSION_START) {
        Some(at) => &log[log[..at].rfind('\n').map_or(0, |n| n + 1)..],
        None => log,
    }
}

/// A line without its stream and time prefix (`[stderr] 2026-...Z  `).
fn body(line: &str) -> &str {
    let rest = line.strip_prefix("[stderr] ").or_else(|| line.strip_prefix("[stdout] ")).unwrap_or(line);
    match rest.split_once(' ') {
        Some((stamp, after)) if stamp.len() >= 20 && stamp.ends_with('Z') && stamp.as_bytes()[0].is_ascii_digit() => {
            after.trim_start()
        }
        _ => rest,
    }
}

/// The shape of a line: its body with every run of digits as `#`.
pub(crate) fn shape(line: &str) -> String {
    let mut out = String::with_capacity(120);
    let mut digits = false;
    for c in body(line).chars().take(160) {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
        } else {
            out.push(c);
            digits = false;
        }
    }
    out
}

pub(crate) fn level(line: &str) -> Option<&'static str> {
    let b = body(line);
    if b.starts_with("ERROR ") {
        Some("ERROR")
    } else if b.starts_with("WARN ") {
        Some("WARN")
    } else {
        None
    }
}

/// Whether a line is one of those that tell what the session ran on and with.
pub(crate) fn is_key_line(line: &str) -> bool {
    use std::sync::LazyLock;
    static MARKERS: LazyLock<Vec<String>> = LazyLock::new(|| KEY_MARKERS.iter().map(|m| m.to_ascii_lowercase()).collect());
    let lower = line.to_ascii_lowercase();
    MARKERS.iter().any(|m| lower.contains(m.as_str()))
}

fn cut(line: &str) -> String {
    if line.chars().count() <= LINE_CUT {
        return line.to_owned();
    }
    let mut out: String = line.chars().take(LINE_CUT).collect();
    out.push_str(CUT_MARK);
    out
}

/// What the bundle tells of the last session.
pub struct LogDigest {
    pub key_lines: Vec<String>,
    /// Each distinct warning or error: its count and its first line.
    pub warnings: Vec<(usize, String)>,
    pub warning_kinds: usize,
    pub lines: usize,
    pub periodic_left_out: usize,
    pub tail: String,
}

pub fn digest(log: &str, tail_lines: usize) -> LogDigest {
    use std::collections::HashMap;
    let session = last_session(log);
    let lines: Vec<&str> = session.lines().collect();
    let mut shapes: HashMap<String, usize> = HashMap::new();
    for line in &lines {
        *shapes.entry(shape(line)).or_default() += 1;
    }
    let mut key_lines = Vec::new();
    let mut seen_key: HashMap<String, ()> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut first: HashMap<String, (usize, String)> = HashMap::new();
    for line in &lines {
        let key = is_key_line(line);
        if let Some(level) = level(line) {
            let k = shape(line);
            match first.get_mut(&k) {
                Some(entry) => entry.0 += 1,
                None => {
                    let _ = level;
                    first.insert(k.clone(), (1, cut(line)));
                    order.push(k);
                }
            }
        } else if key && key_lines.len() < MOST_KEY_LINES && seen_key.insert(shape(line), ()).is_none()
            || key && line.contains("settings       menu:") && key_lines.len() < MOST_KEY_LINES
        {
            key_lines.push(cut(line));
        }
    }
    // Errors first, then the most frequent warnings, each in first-seen order within its count.
    let warning_kinds = order.len();
    let mut warnings: Vec<(usize, String)> = order.iter().map(|k| first[k].clone()).collect();
    warnings.sort_by_key(|(count, line)| (level(line) != Some("ERROR"), std::cmp::Reverse(*count)));
    warnings.truncate(MOST_WARNINGS);
    let mut kept: Vec<&str> = Vec::new();
    let mut periodic_left_out = 0;
    for line in lines.iter().rev() {
        if kept.len() == tail_lines {
            break;
        }
        if level(line).is_none() && shapes.get(&shape(line)).is_some_and(|n| *n >= PERIODIC) {
            periodic_left_out += 1;
            continue;
        }
        kept.push(line);
    }
    kept.reverse();
    LogDigest {
        key_lines,
        warnings,
        warning_kinds,
        lines: lines.len(),
        periodic_left_out,
        tail: kept.iter().map(|l| cut(l)).collect::<Vec<_>>().join("\n"),
    }
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
}

pub struct Inputs<'a> {
    pub version: &'a str,
    pub build_id: &'a str,
    pub hardware: &'a Hardware,
    pub config: Option<&'a Config>,
    pub config_error: Option<String>,
    pub last_launch_env: &'a [(String, String)],
    pub inherited_env: &'a [(String, String)],
    pub log_name: &'a str,
    pub log: Option<LogDigest>,
}

pub fn build(inputs: &Inputs, anonymizer: &Anonymizer) -> String {
    let mut s = String::new();
    let hw = inputs.hardware;
    let _ = writeln!(s, "TEQUILA support bundle");
    let _ = writeln!(s, "Version: {}", inputs.version);
    let _ = writeln!(s, "Build id: {}", inputs.build_id);
    let _ = writeln!(s);

    let _ = writeln!(s, "== System ==");
    let _ = writeln!(s, "OS: {}", hw.os);
    let hybrid = match hw.cpu.hybrid {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    let _ = writeln!(
        s,
        "CPU: {} ({} threads, hybrid: {hybrid}, X3D: {})",
        hw.cpu.name.as_deref().unwrap_or("unknown"),
        hw.cpu.logical_cores,
        if hw.cpu.x3d { "yes" } else { "no" },
    );
    let _ = writeln!(s, "GPU: {}", hw.gpu.as_deref().unwrap_or("unknown"));
    let vram = hw.vram_bytes.map(|b| gib(b as u64));
    let budget = hw.vram_budget_bytes.map(gib);
    let _ = writeln!(
        s,
        "VRAM: {} (budget {})",
        vram.as_deref().unwrap_or("unknown"),
        budget.as_deref().unwrap_or("unknown"),
    );
    let _ = writeln!(
        s,
        "RAM: {}",
        hw.ram_bytes.map(gib).as_deref().unwrap_or("unknown")
    );
    let _ = writeln!(s, "CPU Profile (Auto): {}", hw.cpu_auto.reason);
    let _ = writeln!(s);

    let _ = writeln!(s, "== Launcher settings ==");
    match (inputs.config, &inputs.config_error) {
        (Some(config), _) => {
            let json = serde_json::to_string_pretty(&serde_json::json!({
                "launch": &config.launch,
                "theme": &config.theme,
                "paths": {
                    "gameDir": file_name_only(&config.paths.game_dir),
                    "tequilaExe": file_name_only(&config.paths.larp_exe),
                    "dataDirSet": !config.paths.data_dir.as_os_str().is_empty(),
                    "cacheDirSet": !config.paths.cache_dir.as_os_str().is_empty(),
                    "customBindings": !config.paths.bindings.as_os_str().is_empty(),
                    "customShaderReplace": !config.paths.shader_replace.as_os_str().is_empty(),
                },
            }))
            .unwrap_or_default();
            let _ = writeln!(s, "{json}");
        }
        (None, Some(error)) => {
            let _ = writeln!(s, "Could not read launcher-config.json: {error}");
        }
        (None, None) => {
            let _ = writeln!(s, "No launcher-config.json yet.");
        }
    }
    let _ = writeln!(s);

    let _ = writeln!(s, "== LARP_* set by the launcher (last Play this session) ==");
    write_env(&mut s, inputs.last_launch_env, "No game launched since the launcher opened.");
    let _ = writeln!(s, "== LARP_* inherited from the environment ==");
    write_env(&mut s, inputs.inherited_env, "None.");

    write_log(&mut s, inputs.log_name, inputs.log.as_ref(), LOG_TAIL_LINES);
    anonymizer.clean(&s) + "\n"
}

fn write_log(s: &mut String, name: &str, log: Option<&LogDigest>, tail_lines: usize) {
    match log {
        Some(log) if log.lines > 0 => {
            let _ = writeln!(
                s,
                "== {name}: last game session ({} lines) ==",
                log.lines
            );
            for line in &log.key_lines {
                let _ = writeln!(s, "{line}");
            }
            let _ = writeln!(s);
            let _ = writeln!(
                s,
                "== Warnings and errors of the session ({} kinds, each once with its count) ==",
                log.warning_kinds
            );
            if log.warnings.is_empty() {
                let _ = writeln!(s, "None.");
            }
            for (count, line) in &log.warnings {
                let _ = writeln!(s, "{count:>6}x {line}");
            }
            let _ = writeln!(s);
            let _ = writeln!(
                s,
                "== {name} (last {tail_lines} lines; {} periodic counter lines left out) ==",
                log.periodic_left_out
            );
            let _ = writeln!(s, "{}", log.tail);
        }
        _ => {
            let _ = writeln!(s, "== {name} ==");
            let _ = writeln!(s, "No session log found.");
        }
    }
}

/// The native version: which of its files are there and how large, its logs, and what its pack lacks. Never a file
/// made from the game's, only that list of names. `None`: there is nothing of it.
fn native_section(config: &Config, logs: &Path) -> Option<String> {
    let folder = native::folder(&config.paths.larp_exe)?;
    // (A log the player asked for elsewhere has the native ones beside it.)
    let start_log = std::env::var_os("LARP_LOG_FILE").filter(|v| !v.is_empty()).map_or_else(|| logs.join(native::START_LOG), Into::into);
    let found = native::logs(&native::log_beside(&start_log));
    if !native::chosen(config) && !folder.is_dir() && found.is_empty() {
        return None;
    }
    let mut s = String::new();
    let _ = writeln!(s, "\n== Native version ==");
    if let Ok(state) = native::state(config) {
        let free = |bytes: Option<u64>| bytes.map_or_else(|| "unknown".into(), gib);
        let _ = writeln!(s, "Chosen: {}", if native::chosen(config) { "yes" } else { "no" });
        let _ = writeln!(s, "Files missing: {}", if state.missing.is_empty() { "none".into() } else { state.missing.join(", ") });
        let _ = writeln!(s, "Pack made: {}", if state.made { "yes" } else { "no" });
        let _ = writeln!(s, "Made files: {}, pipelines: {}", gib(state.made_bytes), gib(state.pipeline_bytes));
        let _ = writeln!(s, "Free: {} (native folder), {} (cache)", free(state.free_bytes), free(state.cache_free_bytes));
    }
    let list = read_end(&folder.join(native::MISSING_LIST));
    let lines: Vec<&str> = list.iter().flat_map(|text| text.lines()).collect();
    let _ = writeln!(s, "\n== {} ({} lines, the first {NATIVE_TAIL_LINES}) ==", native::MISSING_LIST, lines.len());
    match lines.is_empty() {
        true => _ = writeln!(s, "None."),
        false => lines.iter().take(NATIVE_TAIL_LINES).for_each(|line| _ = writeln!(s, "{}", cut(line))),
    }
    for log in found.into_iter().take(MOST_NATIVE_LOGS) {
        let name = log.file_name().unwrap_or_default().to_string_lossy();
        let _ = writeln!(s);
        write_log(&mut s, &name, read_end(&log).map(|text| digest(&text, NATIVE_TAIL_LINES)).as_ref(), NATIVE_TAIL_LINES);
    }
    Some(s)
}

fn looks_windows_abs(value: &str) -> bool {
    let b = value.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/'))
        || value.starts_with(r"\\")
}

fn write_env(s: &mut String, env: &[(String, String)], empty: &str) {
    if env.is_empty() {
        let _ = writeln!(s, "{empty}");
    }
    for (key, value) in env {
        let value = if looks_secret(key) {
            REDACTED.to_owned()
        } else if Path::new(value).is_absolute() {
            file_name_only(Path::new(value))
        } else if looks_windows_abs(value) {
            let last = value
                .rsplit(['\\', '/'])
                .find(|part| !part.is_empty())
                .unwrap_or("");
            if last.is_empty() { "<path>".to_owned() } else { format!(r"<path>\{last}") }
        } else {
            value.clone()
        };
        let _ = writeln!(s, "{key}={value}");
    }
    let _ = writeln!(s);
}

/// Personal folders are not needed to help: keep only the last component.
pub(crate) fn file_name_only(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return String::new();
    }
    match path.file_name() {
        Some(name) => format!("<path>\\{}", name.to_string_lossy()),
        None => "<path>".to_owned(),
    }
}

/// Inherited `LARP_*` variables, sorted.
pub fn inherited_larp_env() -> Vec<(String, String)> {
    let mut env: Vec<_> = std::env::vars()
        .filter(|(key, _)| key.to_ascii_uppercase().starts_with("LARP_"))
        .collect();
    env.sort();
    env
}

/// Writes the bundle to `<base>/logs/support-bundle.txt` and returns it with
/// the saved path (anonymized for display).
pub fn collect(
    base: &Path,
    hardware: &Hardware,
    last_launch_env: &[(String, String)],
    build_id: &str,
) -> Result<(String, String)> {
    let (config, config_error) = if base.join("launcher-config.json").is_file() {
        match Config::load(base) {
            Ok(config) => (Some(config), None),
            Err(error) => (None, Some(format!("{error:#}"))),
        }
    } else {
        (None, None)
    };
    let logs = base.join("logs");
    let inherited = inherited_larp_env();
    let inputs = Inputs {
        version: env!("CARGO_PKG_VERSION"),
        build_id,
        hardware,
        config: config.as_ref(),
        config_error,
        last_launch_env,
        inherited_env: &inherited,
        log_name: "launcher.log",
        log: read_end(&logs.join("launcher.log")).map(|log| digest(&log, LOG_TAIL_LINES)),
    };
    let anonymizer = Anonymizer::from_env();
    let mut text = build(&inputs, &anonymizer);
    if let Some(native) = config.as_ref().and_then(|config| native_section(config, &logs)) {
        text += &(anonymizer.clean(&native) + "\n");
    }
    fs::create_dir_all(&logs).context("Creating the logs folder")?;
    let path = logs.join("support-bundle.txt");
    fs::write(&path, &text).context("Saving support-bundle.txt")?;
    let shown = anonymizer.clean(&path.display().to_string());
    Ok((text, shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anon() -> Anonymizer {
        Anonymizer::new(Some(r"C:\Users\Jane.Doe"), Some("Jane.Doe"))
    }

    #[test]
    fn the_native_version_is_told_by_its_logs_and_never_by_its_pack() {
        let temp = tempfile::tempdir().unwrap();
        let logs = temp.path().join("logs");
        fs::create_dir_all(&logs).unwrap();
        let mut config = Config::default();
        config.paths.larp_exe = temp.path().join("tequila.exe");
        assert!(native_section(&config, &logs).is_none());
        let folder = temp.path().join("native");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("render.pack"), b"OF-THE-GAME\n").unwrap();
        fs::write(folder.join(native::MISSING_LIST), "0123456789abcdef pixel\n").unwrap();
        fs::write(logs.join("tequila-native.log"), "2026-12-24T01:00:00.000000Z  INFO x: everything is in place; the game begins\n2026-12-24T01:00:01.000000Z ERROR x: gone\n").unwrap();
        // (A long session: what it began with is told all the same.)
        let long: String = (0..400).map(|n| format!("2026-12-24T01:00:02.000000Z  INFO x: line {}\n", ["a", "b", "c", "d"][n % 4].repeat(n + 1))).collect();
        fs::write(logs.join("tequila-native-again3.log"), format!("2026-12-24T01:00:00.000000Z  INFO x: the PC: of some kind\n{long}")).unwrap();
        fs::write(logs.join("tequila-native-again2.log"), "2026-12-24T01:00:00.000000Z  INFO x: a second time\n").unwrap();
        fs::write(logs.join("tequila-native-pipelines.log"), "2026-12-24T01:00:00.000000Z  INFO x: compiled 12\n").unwrap();
        let text = native_section(&config, &logs).unwrap();
        for part in ["the PC: of some kind", "Pack made: yes", "0123456789abcdef pixel", "the game begins", "a second time", "compiled 12", "1x 2026-12-24T01:00:01.000000Z ERROR"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(!text.contains("OF-THE-GAME"));
    }

    #[test]
    fn user_folder_and_name_become_user_in_both_slash_styles() {
        let a = anon();
        assert_eq!(
            a.clean(r"C:\Users\jane.doe\AppData\Roaming\x.log"),
            r"<USER>\AppData\Roaming\x.log"
        );
        assert_eq!(a.clean("c:/users/JANE.DOE/Desktop"), "<USER>/Desktop");
        assert_eq!(
            a.clean(r#"{"p":"C:\\Users\\Jane.Doe\\x"}"#),
            r#"{"p":"<USER>\\x"}"#
        );
        assert_eq!(a.clean("logged in as Jane.Doe today"), "logged in as <USER> today");
        assert_eq!(a.clean(r"D:\Games\jane.doe\x"), r"D:\Games\<USER>\x");
    }

    #[test]
    fn user_name_is_replaced_only_as_a_whole_word() {
        let a = Anonymizer::new(None, Some("al"));
        assert_eq!(a.clean("normal value al"), "normal value <USER>");
    }

    #[test]
    fn a_name_is_found_however_it_is_written() {
        let a = Anonymizer::new(Some(r"C:\Users\Jane Doe"), Some("jdoe"));
        for (text, clean) in [
            (r"C:\Users\Jane Doe\AppData", r"<USER>\AppData"),
            (r#""C:\\Users\\jane doe\\x""#, r#""<USER>\\x""#),
            ("c:/users/JANE DOE/x", "<USER>/x"),
            (r"\\?\C:\Users\Jane Doe\x", r"\\?\<USER>\x"),
            (r"C:\Users\Jane Doe", "<USER>"),
            (r"C:\Users\Jane Doeson\x", r"C:\Users\<USER>\x"),
            // Another account of the same PC, and the short name Windows gives a long one.
            (r"D:\Users\bob smith\x", r"D:\Users\<USER>\x"),
            (r"C:\Users\JANEDO~1\AppData\Local\Temp\x", r"C:\Users\<USER>\AppData\Local\Temp\x"),
            ("/home/jane/.steam/x", "/home/<USER>/.steam/x"),
            ("by JDOE, Jane Doe.", "by <USER>, <USER>."),
            ("jdoes jdoe2 _jdoe jdoe-pc jdoe.txt", "jdoes jdoe2 _<USER> <USER>-pc <USER>.txt"),
        ] {
            assert_eq!(a.clean(text), clean, "{text}");
        }
        // One letter that is two in lower case, a name that is not in Latin letters, and a letter of several bytes before it.
        let a = Anonymizer::new(Some("C:\\Users\\\u{130}lker"), Some("\u{130}lker"));
        assert_eq!(a.clean("C:\\Users\\\u{130}lker\\x \u{130}LKER \u{e9}\u{130}lker"), "<USER>\\x <USER> \u{e9}\u{130}lker");
        let a = Anonymizer::new(Some("C:\\Users\\\u{418}\u{432}\u{430}\u{43d}"), None);
        assert_eq!(a.clean("C:\\Users\\\u{438}\u{432}\u{430}\u{43d}\\x \u{418}\u{412}\u{410}\u{41d}"), "<USER>\\x <USER>");
    }

    #[test]
    fn folders_outside_the_profile_are_hidden_too() {
        let mut a = Anonymizer::new(Some(r"C:\Users\Jane Doe"), Some("jdoe"));
        a.short_paths = true;
        a.add_folder(r"D:\Janes Games\The Game", "<GAME>");
        a.add_folder(r"C:\Users\Jane Doe\Secret\Tequila", "<TEQUILA>");
        a.add_folder("", "<DATA>");
        a.add_folder(r"E:\", "<DATA>");
        for (text, clean) in [
            (r"D:\Janes Games\The Game\default.xex", r"<GAME>\default.xex"),
            (r#""d:\\janes games\\the game\\x""#, r#""<GAME>\\x""#),
            ("game D:/Janes Games/The Game, ok", "game <GAME>, ok"),
            // Under the profile, and in a text that was cleaned before.
            (r"C:\Users\Jane Doe\Secret\Tequila\logs", r"<TEQUILA>\logs"),
            (r"<USER>\Secret\Tequila\logs", r"<TEQUILA>\logs"),
            // A folder nobody named.
            (r"open F:\My Things\old\x.dll: failed", r"open <path>\x.dll: failed"),
            (r"C:\Windows\System32\d3d12.dll", r"C:\Windows\System32\d3d12.dll"),
            (r"Z:\home\jane\Games\x", r"Z:\home\<USER>\Games\x"),
            ("Z:/run/media/jane/disk/x", "Z:/run/media/<USER>/disk/x"),
            (r"game:\media\a\b.rpf", r"game:\media\a\b.rpf"),
        ] {
            assert_eq!(a.clean(text), clean, "{text}");
        }
    }

    #[test]
    fn a_line_cut_within_a_path_keeps_no_part_of_a_name() {
        let a = Anonymizer::new(Some(r"C:\Users\Jane Doe"), Some("Jane Doe"));
        for (text, clean) in [
            (r#"a "D:\x" opens C:\Users\Jane D [...]"#, r#"a "D:\x" opens <path> [...]"#),
            (r"opens D:\Janes Ga [...]", "opens <path> [...]"),
            ("a long line about shadows [...]", "a long line about shadows [...]"),
        ] {
            assert_eq!(a.clean(text), clean, "{text}");
        }
    }

    #[test]
    fn an_account_with_a_common_word_for_a_name_leaves_the_log_readable() {
        let a = Anonymizer::new(Some(r"C:\Users\User"), Some("User"));
        assert_eq!(a.clean(r"user mode C:\Users\User\x"), r"user mode <USER>\x");
    }

    #[test]
    fn what_names_a_device_an_account_or_a_network_is_taken_out() {
        let a = anon();
        for (text, clean) in [
            (
                r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#b&d3e9ee4&8&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}",
                r"\\?\hid#{00001124-0000-1000-8000-00805f9b34fb}_vid&0002054c_pid&0ce6#<ID>#{4d1e55b2-f16f-11cf-88cb-001111000030}",
            ),
            (r"HID\VID_054C&PID_0CE6&MI_03\9&7CC23DF&0&0000", r"HID\VID_054C&PID_0CE6&MI_03\<ID>"),
            ("pad a4:53:85:12:9f:01 joined", "pad <ID> joined"),
            ("GPU-3f2b9c1a-1111-2222-3333-444455556666", "<ID>"),
            ("at 192.168.1.20 and 84.12.3.9:4711", "at <IP> and <IP>:4711"),
            ("mail jane@example.co.uk now", "mail <EMAIL> now"),
            (r#"{"serial_number": "S5GX123", "xuid": 2533274}"#, r#"{"serial_number": "<ID>", "xuid": <ID>}"#),
            ("Gamertag: Jane123", "Gamertag: <ID>"),
        ] {
            assert_eq!(a.clean(text), clean, "{text}");
        }
        for line in [
            "driver 32.0.16.2147; dlss 310.5.2.0, sl 2.9.0.0, sdk 10.0.22000.0",
            "[stdout] 2026-12-26T18:49:49.973253Z  INFO x::y: a=1 b=[2, 3] c=0x887a0006",
            "larp: unhandled exception 0xc0000005 at larp-image-b99f876b74d4a77f.dll+0x54c59a8 (read 0x34: nothing mapped there)",
            "serialized 12 lists; the serial queue",
        ] {
            assert_eq!(a.clean(line), line);
        }
    }

    #[test]
    fn secrets_are_redacted() {
        let a = anon();
        assert_eq!(a.clean("token=abc123 next=1"), "token=<REDACTED> next=1");
        assert_eq!(
            a.clean(r#"{"apiKey": "zzz", "ok": "yes"}"#),
            r#"{"apiKey": <REDACTED>, "ok": "yes"}"#
        );
        assert_eq!(a.clean("Authorization: Bearer abc.def"), "Authorization: <REDACTED>");
        assert_eq!(a.clean("header Bearer xyz end"), "header Bearer <REDACTED> end");
        assert!(
            !a.clean("posting to https://discord.com/api/webhooks/1/abc")
                .contains("abc")
        );
        assert_eq!(a.clean("LARP_PASSWORD=hunter2"), "LARP_PASSWORD=<REDACTED>");
    }

    #[test]
    fn ordinary_lines_are_untouched() {
        let a = anon();
        for line in [
            r"D:\Games\GTA\tequila.exe",
            "fps: 60 frame time: 16.6 ms",
            "https://github.com/recompdev/tequila",
            "LARP_SUBRENDER_WORKERS=5",
        ] {
            assert_eq!(a.clean(line), line);
        }
    }

    #[test]
    fn the_digest_covers_the_last_session_only() {
        let mut log = String::from("[launcher] Play \u{2022} D:\\old\\tequila.exe\n[stderr] 2026-12-18T10:00:00.000000Z  WARN a: old warning\n");
        log.push_str("[launcher] Play \u{2022} D:\\new\\tequila.exe\n");
        log.push_str("[stderr] 2026-12-19T01:28:44.550079Z  INFO tequila: tequila build version=\"0.4.3\"\n");
        for i in 0..30 {
            log.push_str(&format!("[stderr] 2026-12-19T01:30:{:02}.000000Z  INFO larp_gpu::t4: P78 counters n={i}\n", i % 60));
        }
        for i in 0..5 {
            log.push_str(&format!("[stderr] 2026-12-19T01:31:0{i}.000000Z  WARN larp_gpu::host: hitch: dt_ms={}.2\n", 60 + i));
        }
        log.push_str("[stderr] 2026-12-19T01:32:00.000000Z ERROR larp_gpu::streamline: missing tag\n");
        log.push_str("[stdout] settings       menu: neural_rendering off -> on, at once\n");
        log.push_str("[launcher] Play finished\n");
        let d = digest(&log, 300);
        assert!(!d.warnings.iter().any(|(_, l)| l.contains("old warning")));
        assert_eq!(d.warnings[0].0, 1);
        assert!(d.warnings[0].1.contains("missing tag"));
        assert_eq!(d.warnings[1].0, 5);
        assert!(d.key_lines.iter().any(|l| l.contains("build version")));
        assert!(d.key_lines.iter().any(|l| l.contains("neural_rendering off -> on")));
        assert!(d.key_lines.iter().any(|l| l.contains("Play finished")));
        assert_eq!(d.periodic_left_out, 30);
        assert!(!d.tail.contains("P78"));
        assert!(d.tail.contains("hitch"));
    }

    /// `TEQUILA_BUNDLE_SAMPLE=<launcher.log> cargo test -- --ignored print_a_real_digest --nocapture`
    #[test]
    #[ignore = "reads a real launcher.log named by TEQUILA_BUNDLE_SAMPLE"]
    fn print_a_real_digest() {
        let path = std::env::var("TEQUILA_BUNDLE_SAMPLE").expect("TEQUILA_BUNDLE_SAMPLE");
        let log = read_end(Path::new(&path)).expect("log");
        let d = digest(&log, LOG_TAIL_LINES);
        println!("lines={} kinds={} key={} periodic_out={}", d.lines, d.warning_kinds, d.key_lines.len(), d.periodic_left_out);
        for l in &d.key_lines {
            println!("K {l}");
        }
        for (n, l) in &d.warnings {
            println!("W {n:>6}x {}", l.chars().take(160).collect::<String>());
        }
        println!("TAIL {} bytes", d.tail.len());
    }

    #[test]
    fn shapes_ignore_numbers_and_the_time() {
        assert_eq!(
            shape("[stderr] 2026-12-19T01:31:01.000000Z  WARN larp_gpu::host: hitch: dt_ms=61.2"),
            shape("[stderr] 2026-12-19T01:39:55.123456Z  WARN larp_gpu::host: hitch: dt_ms=79.8")
        );
    }

    #[test]
    fn env_values_drop_personal_paths_and_secrets() {
        let mut s = String::new();
        write_env(
            &mut s,
            &[
                ("LARP_CACHE_DIR".into(), r"D:\Somewhere\cache".into()),
                ("LARP_TOKEN".into(), "x".into()),
                ("LARP_ASYNC_COMPUTE".into(), "0".into()),
            ],
            "",
        );
        assert!(s.contains(r"LARP_CACHE_DIR=<path>\cache"));
        assert!(s.contains("LARP_TOKEN=<REDACTED>"));
        assert!(s.contains("LARP_ASYNC_COMPUTE=0"));
        assert!(!s.contains("Somewhere"));
    }
}
