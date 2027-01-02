//! "Report a problem": one zip with the support bundle, logs and crash records, ready to paste in chat.
//! It is made in the launcher's own folder and stays there: nothing is sent.
//!
//! What names the player or the one PC is taken out of every file ([`support::Anonymizer`]), and no save, no memory
//! dump, no screenshot and nothing made from the game's files ever goes in.
//!
//! Of a session with a journal ([`journal`]) its summary is in it too, and the journal itself while there is room.

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::{
    bindings,
    config::Config,
    hardware::Hardware,
    journal,
    native,
    pcinfo::{self, Module, Pc},
    pcsetup, process, saves,
    sessions::{self, Session},
    settings::{self, Values},
    support::{self, Anonymizer},
    updater,
};

const FORMAT: u32 = 1;
const MOST_CRASHES: usize = 8;
const STALL_LINES: usize = 300;
const MOST_NATIVE_LOGS: usize = 4;
/// Tail cap per extra runtime/mod log (OptiScaler, MFG-Unlocker, VISE, ReShade, etc.).
const EXTRA_LOG_MAX_BYTES: u64 = 512 * 1024;
/// So much of whole journals goes into one report: they shrink to about half in the zip, and a chat takes 10 MB.
const MOST_JOURNALS: u64 = 14 << 20;
/// So many reports are kept.
const MOST_REPORTS: usize = 10;
const PREFIX: &str = "tequila-report-";

/// Allowlisted external runtime & mod logs/configs useful for diagnosing graphics, frame-gen, and mod issues.
/// Checked case-insensitively across Tequila, Native, MFG, Mods/Plugins, Logs, and Game directories.
const EXTRA_DIAGNOSTIC_FILES: &[&str] = &[
    // OptiScaler, dlssg-to-xefg / dlssg-to-fsr3, FakeNvapi
    "optiscaler.log",
    "optiscaler.ini",
    "dlssg_to_xefg.log",
    "dlssg_to_fsr3.log",
    "nvngx.log",
    "fakenvapi.log",
    "fakenvapi.ini",
    // MFG-Unlocker & XeMFG
    "mfg-unlocker.log",
    "mfgunlocker.log",
    "rtxmfg-universal.log",
    "rtxmfg-universal.json",
    "rtx40mfg-ui.ini",
    "xemfg.log",
    // Streamline & DLSS INT8
    "sl.log",
    "streamline.log",
    "dlssg_sm86.log",
    "nvngx_dlss.log",
    // Mod loaders & common gameplay/graphics mods
    "vise.log",
    "vise.ini",
    "vicehook.log",
    "dinput8.log",
    "winmm.log",
    "reshade.log",
    "dynamicweatherseasons.log",
    "rain-fix.log",
    "variableweather.log",
    "truekeys.log",
];

/// What a report is made from.
pub struct Request<'a> {
    pub base: &'a Path,
    pub hardware: &'a Hardware,
    pub pc: &'a Pc,
    pub launch_env: &'a [(String, String)],
    pub build_id: &'a str,
    /// What PC Setup says.
    pub checks: Vec<pcsetup::Check>,
    pub anonymizer: &'a Anonymizer,
}

#[derive(Debug, Serialize)]
pub struct Entry {
    name: String,
    size: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub name: String,
    pub size: u64,
    /// Each file in it, with its size.
    pub files: Vec<Entry>,
    /// When each session began, the newest first (seconds since 1970).
    pub sessions: Vec<Option<u64>>,
    /// The short text, for a chat.
    pub summary: String,
}

pub fn folder(base: &Path) -> PathBuf {
    base.join("logs").join("reports")
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

fn changed(path: &Path) -> Option<u64> {
    Some(fs::metadata(path).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

fn text_of(path: &Path) -> Option<String> {
    fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Reads a UTF-8 diagnostic text file, keeping at most the last `EXTRA_LOG_MAX_BYTES` bytes so huge
/// third-party logs (OptiScaler, ReShade, VISE) stay fast and compact in the report zip.
fn tail_text_of(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len == 0 {
        return None;
    }
    if len <= EXTRA_LOG_MAX_BYTES {
        let mut bytes = Vec::with_capacity(len as usize);
        file.read_to_end(&mut bytes).ok()?;
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    file.seek(SeekFrom::End(-(EXTRA_LOG_MAX_BYTES as i64))).ok()?;
    let mut bytes = Vec::with_capacity(EXTRA_LOG_MAX_BYTES as usize);
    file.read_to_end(&mut bytes).ok()?;
    let lossy = String::from_utf8_lossy(&bytes);
    let body = lossy.split_once('\n').map_or(lossy.as_ref(), |(_, rest)| rest);
    Some(format!("[truncated to last {} KiB of {} KiB]\n{body}", EXTRA_LOG_MAX_BYTES / 1024, len / 1024))
}

fn is_extra_diagnostic_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    EXTRA_DIAGNOSTIC_FILES.iter().any(|allowed| *allowed == lower)
}

/// Collects allowlisted external runtime/mod logs & configs (OptiScaler, MFG-Unlocker, XeMFG,
/// Streamline, VISE, ViceHook, ReShade, etc.) into `extras/<place>/<filename>`, anonymized.
fn collect_extra_logs(files: &mut Files, base: &Path, config: Option<&Config>, anonymizer: &Anonymizer) {
    let mut places: Vec<(&'static str, PathBuf)> = Vec::new();
    let root = config
        .and_then(|c| c.paths.larp_exe.parent().filter(|p| p.is_absolute()).map(Path::to_path_buf))
        .unwrap_or_else(|| base.to_path_buf());
    places.push(("root", root.clone()));
    if base != root {
        places.push(("launcher", base.to_path_buf()));
    }
    places.push(("native", root.join(native::FOLDER)));
    places.push(("mfg", root.join("mfg")));
    places.push(("mods", root.join("mods")));
    places.push(("plugins", root.join("plugins")));
    places.push(("logs", base.join("logs")));
    if let Some(game) = config.map(|c| &c.paths.game_dir).filter(|p| p.is_absolute()) {
        places.push(("game", game.clone()));
        places.push(("game-bin", game.join("bin")));
    }

    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    for (place, dir) in places {
        if !dir.is_dir() {
            continue;
        }
        let canon_dir = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if !seen_dirs.insert(canon_dir) {
            continue;
        }
        let mut found = pcinfo::files(&dir, is_extra_diagnostic_file);
        found.sort();
        for path in found {
            let canon_file = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen_files.insert(canon_file) {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
            let Some(text) = tail_text_of(&path) else { continue };
            let safe_name = anonymizer.clean(name);
            files.text(format!("extras/{place}/{safe_name}"), &text, anonymizer);
        }
    }
}

/// The strings of `value` without what names the player. (Not its text as a whole: names of fields such as `token`
/// are ours.)
fn clean(value: Value, anonymizer: &Anonymizer) -> Value {
    match value {
        Value::String(text) => anonymizer.clean(&text).into(),
        Value::Array(list) => list.into_iter().map(|value| clean(value, anonymizer)).collect(),
        Value::Object(map) => map.into_iter().map(|(key, value)| (key, clean(value, anonymizer))).collect(),
        other => other,
    }
}

/// `anonymizer` with the folders the player chose: where the game, its data and the launcher are.
fn hiding_folders(anonymizer: &Anonymizer, base: &Path, config: Option<&Config>) -> Anonymizer {
    let mut all = anonymizer.clone();
    all.short_paths = true;
    let mut add = |folder: Option<&Path>, with| {
        if let Some(folder) = folder.filter(|folder| folder.is_absolute()) {
            all.add_folder(&folder.to_string_lossy(), with);
        }
    };
    if let Some(Config { paths, .. }) = config {
        add(Some(&paths.game_dir), "<GAME>");
        add(Some(&paths.data_dir), "<DATA>");
        add(Some(&paths.cache_dir), "<CACHE>");
        add(Some(&paths.fast_stream_dir), "<FAST_STREAM>");
        add(Some(&paths.shader_replace), "<SHADERS>");
        add(paths.larp_exe.parent(), "<TEQUILA>");
        add(paths.bindings.parent(), "<BINDINGS>");
    }
    add(Some(base), "<TEQUILA>");
    all
}

/// Every setting in the player's own file, known to this launcher or not.
fn kept_settings(text: &str) -> Values {
    text.lines().filter_map(settings::entry).map(|(key, value)| (key.to_owned(), value.to_owned())).collect()
}

/// What the native game wrote beside `launcher.log`: of a game that was started without the launcher, or that went on
/// after the launcher was closed, only its own log tells.
fn add_native(sessions: &mut Vec<Session>, logs: &[PathBuf]) {
    for path in logs {
        let Some(text) = text_of(path) else { continue };
        let own = Session { play: true, text, ..Session::default() };
        let (Some(started), Some(ended)) = (own.started(), own.ended()) else { continue };
        if !own.text.contains(" tequila_pc::") {
            continue;
        }
        match sessions.iter_mut().find(|session| session.play && session.holds(started)) {
            Some(session) => {
                let there = session.ended().unwrap_or(ended);
                if session.end() == sessions::End::Running && ended > there {
                    let more: Vec<&str> = own.text.lines().skip_while(|line| sessions::time_in(line).is_none_or(|time| time <= there)).collect();
                    session.text += &format!("{}after the launcher was closed\n{}\n", sessions::OURS, more.join("\n"));
                }
            }
            None => sessions.push(own),
        }
    }
    // (A start without any time in it is the newest, if it is the first.)
    if sessions.first().is_some_and(|newest| newest.started().is_some()) {
        sessions.sort_by_key(|session| std::cmp::Reverse(session.started()));
    }
    sessions.truncate(sessions::MOST + 1);
}

/// What is known of `session`: its log first, and what the launcher sees now where that was the same then.
fn facts(session: &Session, newest: bool, request: &Request, config: Option<&Config>, kept: &(Values, Option<u64>)) -> BTreeMap<&'static str, Value> {
    let mut facts = session.facts();
    let pc = request.pc;
    let mut put = |key: &'static str, value: Option<Value>| {
        if let Some(value) = value {
            facts.entry(key).or_insert(value);
        }
    };
    put("linux", Some(pc.wine.is_some().into()));
    if newest {
        put("gpu", pc.gpu.clone().map(Into::into));
        put("vram_mib", pc.vram_mib.map(Into::into));
        put("driver", pc.driver.as_deref().and_then(|driver| driver.parse::<f64>().ok()).map(Into::into));
        put("windows_build", pc.windows_build.map(Into::into));
        put("ram_gib", pc.ram_mib.map(|ram| ((ram as f64 / 102.4).round() / 10.0).into()));
        if session.build().is_some_and(|build| build == request.build_id) {
            put("version", Some(updater::CURRENT_VERSION.into()));
        }
    }
    // A setting that was changed since, or that a check held at another value, says nothing of that session.
    let ended = session.ended();
    let still = |changed: Option<u64>| changed.is_some_and(|changed| newest && ended.is_none_or(|ended| changed <= ended + 5));
    if session.check_step().is_none() {
        if still(kept.1) {
            for (key, value) in sessions::setting_facts(kept.0.iter().map(|(key, value)| (key.as_str(), value.as_str()))) {
                put(key, Some(value));
            }
        }
        if still(changed(&request.base.join("launcher-config.json"))) {
            put("profile", config.map(|config| config.launch.console.clone().into()));
        }
    }
    facts
}

/// The mods of both kinds of folder, and the files that Windows loads in place of its own.
fn modules(config: &Config) -> (Vec<Module>, Vec<Module>) {
    let Some(root) = config.paths.larp_exe.parent().filter(|root| root.is_absolute()) else { return Default::default() };
    let folder = root.join("mods");
    let off = larp_modman::is_all_off(&folder) || larp_modman::env_off();
    let mut mods: Vec<Module> = larp_modman::list(&folder)
        .unwrap_or_default()
        .iter()
        .filter_map(|entry| pcinfo::module(&entry.path, "mods", entry.enabled && !off))
        .collect();
    let native = root.join(native::FOLDER);
    let is_mod = |name: &str| name.to_ascii_lowercase().ends_with(".asi");
    let mut proxies = Vec::new();
    for (folder, place) in [(root, "beside tequila.exe"), (native.as_path(), "native")] {
        mods.extend(pcinfo::files(folder, is_mod).iter().filter_map(|path| pcinfo::module(path, place, true)));
        proxies.extend(pcinfo::files(folder, pcinfo::is_proxy).iter().filter_map(|path| pcinfo::module(path, place, true)));
        for (inner, ends) in [("plugins", [".dll", ".asi"]), ("scripts", [".dll", ".lua"])] {
            let taken = |name: &str| ends.iter().any(|end| name.to_ascii_lowercase().ends_with(end));
            let place = if place == "native" { format!("native\\{inner}") } else { inner.to_owned() };
            mods.extend(pcinfo::files(&folder.join(inner), taken).iter().filter_map(|path| pcinfo::module(path, &place, true)));
        }
    }
    (mods, proxies)
}

/// The journal of each session that has one: what the report says of it, in the order of `sessions`. The newest get the room first.
fn add_journals(files: &mut Files, folder: Option<&Path>, sessions: &[Session], anonymizer: &Anonymizer) -> Vec<Value> {
    let mut room = MOST_JOURNALS;
    let mut add = |n: usize, session: &Session| {
        let taken = journal::for_report(folder?, |time| session.holds(time), room, |said| anonymizer.finds_in(said))?;
        let name = |ending| format!("journals/session-{}.{ending}", n + 1);
        let mut about = json!({ "level": taken.level, "size": taken.size, "left_out": taken.left_out });
        if let Some(summary) = &taken.summary {
            files.text(name("txt"), summary, anonymizer);
            about["summary"] = name("txt").into();
        }
        if let Some(whole) = taken.whole {
            room -= taken.size;
            files.list.push((name("tqj"), whole));
            about["whole"] = name("tqj").into();
        }
        Some(about)
    };
    sessions.iter().enumerate().map(|(n, session)| add(n, session).unwrap_or_default()).collect()
}

struct Files {
    list: Vec<(String, Vec<u8>)>,
}

impl Files {
    /// A text, without what names the player.
    fn text(&mut self, name: impl Into<String>, text: &str, anonymizer: &Anonymizer) {
        if !text.trim().is_empty() {
            self.list.push((name.into(), (anonymizer.clean(text) + "\n").into_bytes()));
        }
    }

    fn zip(&self, to: &Path) -> Result<()> {
        let part = to.with_extension("part");
        let write = || {
            let mut zip = zip::ZipWriter::new(fs::File::create(&part)?);
            let options = zip::write::SimpleFileOptions::default().large_file(false).compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in &self.list {
                zip.start_file(name, options)?;
                zip.write_all(bytes)?;
            }
            zip.finish()?.sync_all()?;
            fs::rename(&part, to)?;
            Result::<()>::Ok(())
        };
        write().inspect_err(|_| _ = fs::remove_file(&part)).context("Writing the report")
    }
}

/// Lets go of the oldest reports.
fn tidy(folder: &Path) {
    let mut old = pcinfo::files(folder, is_report);
    old.sort_by(|a, b| changed(a).unwrap_or(0).cmp(&changed(b).unwrap_or(0)).then_with(|| a.cmp(b)));
    old.truncate(old.len().saturating_sub(MOST_REPORTS));
    for path in old {
        let _ = fs::remove_file(path);
    }
}

fn report_version(version: &str) -> String {
    let clean: String = version
        .trim()
        .trim_start_matches(['v', 'V'])
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        .collect();
    if clean.is_empty() || clean.contains("..") || clean.starts_with('.') || clean.ends_with('.') {
        String::new()
    } else {
        clean
    }
}

fn report_name(version: &str, stamp: &str) -> String {
    let ver = report_version(version);
    if ver.is_empty() {
        format!("{PREFIX}{stamp}.zip")
    } else {
        format!("tequila-v{ver}-report-{stamp}.zip")
    }
}

fn is_stamp(rest: &str) -> bool {
    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

fn is_report(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".zip") else { return false };
    if let Some(stamp) = stem.strip_prefix(PREFIX) {
        return is_stamp(stamp);
    }
    let Some(rest) = stem.strip_prefix("tequila-v") else { return false };
    let Some((ver, stamp)) = rest.split_once("-report-") else { return false };
    !ver.is_empty()
        && !ver.contains("..")
        && !ver.starts_with('.')
        && !ver.ends_with('.')
        && ver.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && is_stamp(stamp)
}

/// The report `name` in the launcher's folder, for showing or copying it.
pub fn path_of(base: &Path, name: &str) -> Result<PathBuf> {
    ensure!(is_report(name), "This is no report");
    let path = folder(base).join(name);
    ensure!(path.is_file(), "The report is no longer there");
    Ok(path)
}

/// `summary` with the version the newest session ran under its own `Build id:` line: the launcher that makes the report
/// may have been updated since.
fn with_last_session(summary: &str, session: Option<&Session>, launcher: &str, anonymizer: &Anonymizer) -> String {
    let Some((version, build)) = session.map(|session| (session.version(), session.build())) else { return summary.to_owned() };
    if version.is_none() && build.is_none() {
        return summary.to_owned();
    }
    let build = build.map_or_else(String::new, |build| format!(" (build {})", build.trim_end_matches(';')));
    // (Not "session: ", which the anonymizer takes for a secret's name.)
    let mut said = format!("Last game session ran: {}{build}\n", version.unwrap_or("unknown version"));
    if let Some(version) = version.filter(|version| *version != launcher) {
        said += &format!("Warning: the last session ran {version}, not this launcher's {launcher}.\n");
    }
    let said = anonymizer.clean(&said) + "\n";
    let mut out = summary.to_owned();
    let at = out.find("\nBuild id: ").and_then(|at| out[at + 1..].find('\n').map(|end| at + end + 2)).unwrap_or(0);
    out.insert_str(at, &said);
    out
}

pub fn make(request: &Request) -> Result<Report> {
    let logs = request.base.join("logs");
    let config = request.base.join("launcher-config.json").is_file().then(|| Config::load(request.base).ok()).flatten();
    let anonymizer = &hiding_folders(request.anonymizer, request.base, config.as_ref());
    let data = config.as_ref().map(|config| config.paths.data_dir.clone()).filter(|data| data.is_absolute());
    let title = data.as_ref().map(|data| data.join(saves::TITLE));

    // The sessions, with what lies beside the launcher's log.
    let start_log = std::env::var_os("LARP_LOG_FILE").filter(|v| !v.is_empty()).map_or_else(|| logs.join(native::START_LOG), PathBuf::from);
    let native_logs: Vec<PathBuf> = native::logs(&native::log_beside(&start_log)).into_iter().take(MOST_NATIVE_LOGS).collect();
    let mut all = sessions::last(&logs.join("launcher.log"));
    add_native(&mut all, &native_logs);
    let crashes = title.as_ref().and_then(|title| text_of(&title.join("crashes.log"))).unwrap_or_default();
    let mut records = sessions::crash_records(&crashes);
    sessions::add_crashes(&mut all, &records);
    let prepared: Vec<Session> = all.extract_if(.., |session| !session.play).collect();
    all.truncate(sessions::MOST);
    let settings_text = title.as_ref().and_then(|title| text_of(&title.join("settings.ini"))).unwrap_or_default();
    let kept = (kept_settings(&settings_text), data.as_ref().and_then(|data| changed(&settings::path(data))));

    let session_facts: Vec<BTreeMap<&'static str, Value>> = all
        .iter()
        .enumerate()
        .map(|(n, session)| facts(session, n == 0, request, config.as_ref(), &kept))
        .collect();

    let mut files = Files { list: Vec::new() };
    for (n, session) in all.iter().enumerate() {
        files.text(format!("sessions/session-{}.log", n + 1), &sessions::condensed(session), anonymizer);
    }
    let journals = add_journals(&mut files, title.as_ref().map(|title| title.join("journal")).as_deref(), &all, anonymizer);
    if let Some(session) = prepared.first() {
        files.text("sessions/prepare-shaders.log", &sessions::condensed(session), anonymizer);
    }
    records.drain(..records.len().saturating_sub(MOST_CRASHES));
    files.text("crashes.log", &records.iter().flat_map(|(_, lines)| lines.iter().map(String::as_str)).collect::<Vec<_>>().join("\n"), anonymizer);
    if let Some(stalls) = data.as_ref().and_then(|data| text_of(&data.join("stalls.log"))) {
        let lines: Vec<&str> = stalls.lines().collect();
        files.text("stalls.log", &lines[lines.len().saturating_sub(STALL_LINES)..].join("\n"), anonymizer);
    }
    for path in native_logs.iter().chain([&start_log]) {
        if let (Some(text), Some(name)) = (text_of(path), path.file_name().and_then(|name| name.to_str())) {
            files.text(format!("native/{}", anonymizer.clean(name)), &sessions::condensed(&Session { play: true, text, ..Session::default() }), anonymizer);
        }
    }
    files.text("settings/settings.ini", &settings_text, anonymizer);
    if let Some(config) = &config {
        let mut launch = serde_json::to_value(&config.launch)?;
        if let Some(own) = launch.get_mut("mfgUnlocker") {
            *own = support::file_name_only(&config.launch.mfg_unlocker).into();
        }
        files.text("settings/launch.json", &serde_json::to_string_pretty(&clean(launch, anonymizer))?, anonymizer);
        let bindings = bindings::resolve_path(&config.paths.bindings, &config.paths.game_dir, request.base);
        files.text("settings/bindings.ini", &text_of(&bindings).unwrap_or_default(), anonymizer);
    }
    let (summary, _) = support::collect(request.base, request.hardware, request.launch_env, request.build_id)?;
    let summary = with_last_session(&summary, all.first(), updater::CURRENT_VERSION, anonymizer);
    files.text("summary.txt", &summary, anonymizer);
    collect_extra_logs(&mut files, request.base, config.as_ref(), anonymizer);

    let (mods, proxies) = config.as_ref().map(modules).unwrap_or_default();
    let time = now();
    let told: Vec<Value> = all
        .iter()
        .zip(&session_facts)
        .enumerate()
        .map(|(n, (session, facts))| {
            json!({
                "id": n + 1,
                "started": session.started().map(sessions::stamp),
                "ended": session.ended().map(sessions::stamp),
                "renderer": session.renderer(),
                "build": session.build(),
                "ending": session.end().name(),
                "message": session.verdict(),
                "exit_code": session.exit_code().map(|code| format!("0x{code:08x}")),
                "native_refused": session.native_refused(),
                "check": session.check_step(),
                "facts": facts,
                "log": format!("sessions/session-{}.log", n + 1),
                "journal": journals[n],
            })
        })
        .collect();
    let exe = config.as_ref().map(|config| config.paths.larp_exe.clone()).unwrap_or_default();
    let native_folder = native::folder(&exe);
    let mut about = Map::new();
    for (key, value) in [
        ("format", FORMAT.into()),
        ("created", sessions::stamp(time).into()),
        ("launcher", json!({ "version": updater::CURRENT_VERSION, "build": request.build_id })),
        (
            "engine",
            json!({
                "host_build": updater::installed_build_id(&exe),
                "native_build": native_folder.as_deref().and_then(|folder| updater::installed_build_id(&folder.join(native::MAKER))),
                "chosen": config.as_ref().map(|config| &config.launch.engine),
                "native_folder": native_folder.is_some_and(|folder| folder.is_dir()),
            }),
        ),
        ("pc", serde_json::to_value(request.pc)?),
        ("checks", request.checks.iter().map(|check| json!({ "id": check.id, "status": check.status, "detail": check.detail })).collect()),
        ("mods", serde_json::to_value(&mods)?),
        ("proxies", serde_json::to_value(&proxies)?),
        ("sessions", told.into()),
    ] {
        about.insert(key.into(), clean(value, anonymizer));
    }
    let names: Vec<Value> = files.list.iter().map(|(name, bytes)| json!({ "name": name, "size": bytes.len() })).collect();
    about.insert("files".into(), names.into());
    files.list.insert(0, ("report.json".into(), serde_json::to_vec_pretty(&about)?));

    let folder = folder(request.base);
    fs::create_dir_all(&folder).context("Creating the folder for reports")?;
    let stamp: String = sessions::stamp(time).replace('T', "-").chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
    let name = report_name(updater::CURRENT_VERSION, &stamp);
    let path = folder.join(&name);
    files.zip(&path)?;
    tidy(&folder);
    Ok(Report {
        name,
        size: fs::metadata(&path)?.len(),
        files: files.list.iter().map(|(name, bytes)| Entry { name: name.clone(), size: bytes.len() }).collect(),
        sessions: all.iter().map(Session::started).collect(),
        summary,
    })
}

/// Encodes a single absolute file path as a Windows `DROPFILES` (`CF_HDROP`) payload:
/// 20-byte header (`pFiles = 20`, `pt = (0, 0)`, `fNC = 0`, `fWide = 1`) followed by UTF-16LE path and double NUL.
fn dropfiles_bytes(path: &Path) -> Result<Vec<u8>> {
    let abs = std::path::absolute(path).context("Resolving the report path")?;
    let text = abs.to_str().context("The report path is not valid Unicode")?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    ensure!(!text.contains('\0'), "The report path contains a NUL byte");
    let mut bytes = Vec::with_capacity(20 + (text.len() + 2) * 2);
    // DROPFILES { pFiles: u32, pt: POINT (2 * i32), fNC: BOOL (i32), fWide: BOOL (i32) }
    bytes.extend_from_slice(&20u32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&1i32.to_le_bytes());
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    Ok(bytes)
}

#[cfg(windows)]
pub(crate) fn copy_file_to_clipboard(path: &Path) -> Result<()> {
    use windows::Win32::{
        Foundation::{GlobalFree, HANDLE},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_HDROP,
        },
    };

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            // SAFETY: only constructed after `OpenClipboard` succeeds.
            let _ = unsafe { CloseClipboard() };
        }
    }

    let payload = dropfiles_bytes(path)?;
    // SAFETY: `GlobalAlloc` allocates movable zero-initialized memory owned by us until `SetClipboardData` succeeds.
    let hglobal = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, payload.len()) }.context("Allocating clipboard memory")?;
    let mut owned = true;
    let result = (|| {
        // SAFETY: `hglobal` is a valid movable allocation of at least `payload.len()` bytes.
        unsafe {
            let dst = GlobalLock(hglobal);
            ensure!(!dst.is_null(), "Locking clipboard memory failed");
            std::ptr::copy_nonoverlapping(payload.as_ptr(), dst.cast::<u8>(), payload.len());
            let _ = GlobalUnlock(hglobal);
        }

        let mut last_error = None;
        for attempt in 0..10 {
            // SAFETY: `None` opens the clipboard associated with the current task.
            match unsafe { OpenClipboard(None) } {
                Ok(()) => {
                    last_error = None;
                    break;
                }
                Err(error) => {
                    last_error = Some(error);
                    if attempt + 1 < 10 {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                }
            }
        }
        if let Some(error) = last_error {
            return Err(error).context("Opening the clipboard");
        }
        let _guard = ClipboardGuard;

        // SAFETY: clipboard is open on this thread.
        unsafe {
            EmptyClipboard().context("Clearing the clipboard")?;
            SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(hglobal.0))).context("Copying the report file to the clipboard")?;
        }
        // Windows owns `hglobal` once `SetClipboardData` succeeds.
        owned = false;
        Ok(())
    })();

    if owned {
        // SAFETY: `SetClipboardData` did not take ownership, so free our allocation.
        unsafe {
            let _ = GlobalFree(Some(hglobal));
        }
    }
    result
}

#[cfg(not(windows))]
pub(crate) fn copy_file_to_clipboard(_path: &Path) -> Result<()> {
    anyhow::bail!("Copying a report file to the clipboard is only supported on Windows")
}

/// Copies the report zip `name` to the Windows clipboard as a file (`CF_HDROP`).
pub fn copy(base: &Path, name: &str) -> Result<()> {
    let path = path_of(base, name)?;
    copy_file_to_clipboard(&path)
}

/// Shows the report in its folder, ready to be dragged into a chat.
pub fn show(base: &Path, name: &str) -> Result<()> {
    let path = path_of(base, name)?;
    process::show_in_folder(&path).context("Opening the folder of the report")
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    const DAY: &str = "2026-12-26T18:";

    /// A launcher's folder of a player called Jane Doe on the PC JANES-RIG, whose name is everywhere it can be.
    fn player() -> (tempfile::TempDir, Anonymizer) {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path();
        let data = base.join("data");
        let title = data.join(saves::TITLE);
        for folder in [&base.join("logs"), &title.join("saves"), &title.join("temp"), &base.join("game"), &base.join("bin").join("mods"), &base.join("bin").join("native")] {
            fs::create_dir_all(folder).unwrap();
        }
        let mut config = Config::default();
        config.paths.data_dir = data.clone();
        config.paths.cache_dir = base.join("cache");
        config.paths.game_dir = base.join("game");
        config.paths.larp_exe = base.join("bin").join("tequila.exe");
        config.launch.mfg_unlocker = PathBuf::from(r"C:\Users\Jane Doe\Desktop\MFGUnlocker.dll");
        fs::write(base.join("launcher-config.json"), serde_json::to_string(&config).unwrap()).unwrap();
        fs::write(base.join("bin").join("tequila.exe"), "MZ").unwrap();
        fs::write(base.join("bin").join("xinput1_4.dll"), "MZ proxy").unwrap();
        fs::write(base.join("bin").join("mods").join("Jane Doe.asi"), "MZ mod").unwrap();
        fs::write(base.join("game").join("bindings.ini"), "; made by jane doe\n[keys]\nforward = W\n").unwrap();
        fs::write(title.join("settings.ini"), "[picture]\nray_tracing = off\nscreenshot_folder = C:\\Users\\Jane Doe\\Shots\n").unwrap();
        fs::write(title.join("saves").join("SGTA50000"), "THE-SAVE").unwrap();
        fs::write(title.join("temp").join("a.dmp"), "THE-DUMP").unwrap();
        fs::write(title.join("crashes.log"), format!("unix time {}, process 7\nlarp: unhandled exception 0x80000003 at tequila.exe+0x56abfa5\n  in C:\\Users\\Jane Doe\\x.dll\n", sessions::time_in(&format!("{DAY}30:05Z")).unwrap())).unwrap();
        fs::write(data.join("stalls.log"), "stall: C:/Users/jane doe/x\n").unwrap();
        fs::write(
            base.join("logs").join("launcher.log"),
            format!(
                "[launcher] Play \u{2022} C:\\Users\\Jane Doe\\Games\\tequila.exe\n[stdout] {DAY}00:00.1Z  INFO tequila_pc::start: this version: aaaaaaaaaaaa-20261226000000\n[stdout] on JANES-RIG as JANE DOE, jane@doe.org, token=hunter2, pad \\\\?\\hid#vid_054c&pid_0ce6&mi_03#9&7cc23df&0&0000#{{x}}\n[stdout] {DAY}05:00.1Z  INFO x: end\n[launcher] Play finished\n\
                 [launcher] Play \u{2022} C:\\Users\\Jane Doe\\Games\\tequila.exe\n[launcher] Launcher 0.7.1 (b) {DAY}29:00Z\n[stdout] {DAY}30:00.1Z  INFO tequila_pc::start: this version: bbbbbbbbbbbb-20261226000000\n[launcher] Ended {DAY}30:06Z with 0x80000003\n[launcher] Game Assertion / Breakpoint (0x80000003): Check\n"
            ),
        )
        .unwrap();
        fs::write(base.join("logs").join("tequila-native.log"), format!("{DAY}40:00.1Z  INFO tequila_pc::start: this version: cccccccccccc-20261226000000\n{DAY}41:00.1Z  INFO x: C:\\Users\\Jane Doe\\y\n{DAY}41:00.2Z  INFO x: game {}, once D:\\Old Games\\GTA\\a.xex\n", base.join("game").display())).unwrap();
        fs::write(base.join("logs").join("tequila-native-pipelines.log"), format!("{}\\x by jane doe\n", base.join("cache").display())).unwrap();
        fs::write(base.join("logs").join("tequila.log"), format!("{DAY}40:00.1Z  INFO larp: starting {} on JANES-RIG\n", base.join("bin").display())).unwrap();
        let mut anonymizer = Anonymizer::new(Some(r"C:\Users\Jane Doe"), Some("Jane Doe"));
        anonymizer.add_name("JANES-RIG", "<PC>");
        (temp, anonymizer)
    }

    fn make_for(base: &Path, anonymizer: &Anonymizer) -> Result<Report> {
        make(&Request {
            base,
            hardware: &crate::hardware::detect(),
            pc: &Pc { gpu: Some("NVIDIA GeForce RTX 4060".into()), ..Pc::default() },
            launch_env: &[("LARP_DATA_DIR".into(), r"C:\Users\Jane Doe\data".into())],
            build_id: "b",
            checks: Vec::new(),
            anonymizer,
        })
    }

    fn opened(path: &Path) -> BTreeMap<String, Vec<u8>> {
        let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
        (0..zip.len())
            .map(|n| {
                let mut file = zip.by_index(n).unwrap();
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).unwrap();
                (file.name().to_owned(), bytes)
            })
            .collect()
    }

    #[test]
    fn a_report_has_what_helps_and_nothing_that_names_the_player() {
        let (temp, anonymizer) = player();
        let base = temp.path();
        let report = make_for(base, &anonymizer).unwrap();
        let files = opened(&path_of(base, &report.name).unwrap());
        for (name, bytes) in &files {
            assert!(!name.starts_with("screenshots/"), "screenshots must not be included: {name}");
            let text = format!("{name}\n{}", String::from_utf8_lossy(bytes)).to_lowercase();
            for secret in [&*base.to_string_lossy().to_lowercase(), "old games", "jane", "janes-rig", "doe.org", "hunter2", "7cc23df", "the-save", "the-dump"] {
                assert!(!text.contains(secret), "{secret} in {name}: {text}");
            }
        }
        for name in [
            "report.json", "summary.txt", "sessions/session-1.log", "sessions/session-2.log", "sessions/session-3.log", "crashes.log", "stalls.log",
            "native/tequila-native.log", "settings/settings.ini", "settings/launch.json", "settings/bindings.ini",
        ] {
            assert!(files.contains_key(name), "{name}");
        }
        assert_eq!(files.len(), report.files.len());
        let expected_summary = format!("{}\n", anonymizer.clean(&report.summary));
        assert!(expected_summary.lines().count() == String::from_utf8_lossy(&files["summary.txt"]).lines().count());
        let native = String::from_utf8_lossy(&files["native/tequila-native.log"]).into_owned();
        assert!(native.contains(r"game <GAME>, once <path>\a.xex"), "{native}");
        let about: Value = serde_json::from_slice(&files["report.json"]).unwrap();
        assert_eq!(about["format"], json!(1));
        assert!(about.get("category").is_none() && about.get("comment").is_none() && about.get("known").is_none() && about.get("check").is_none());
        // The native game that ran without the launcher is the newest session, then the crash, then the good one.
        let told = |key: &str| about["sessions"].as_array().unwrap().iter().map(|s| s[key].clone()).collect::<Vec<_>>();
        assert_eq!(told("ending"), ["running", "crash", "closed"]);
        assert_eq!(told("build")[1], "bbbbbbbbbbbb-20261226000000");
        assert_eq!(told("exit_code")[1], "0x80000003");
        assert_eq!(told("started")[1], "2026-12-26T18:29:00Z");
        assert!(about["sessions"][1].get("screenshots").is_none());
        assert_eq!(about["mods"][0]["name"], "<USER>.asi");
        assert_eq!((&about["proxies"][0]["name"], &about["proxies"][0]["where"]), (&json!("xinput1_4.dll"), &json!("beside tequila.exe")));
        assert!(String::from_utf8_lossy(&files["settings/launch.json"]).contains("<path>"));
        // What it was made from is as it was.
        assert_eq!(fs::read(base.join("data").join(saves::TITLE).join("saves").join("SGTA50000")).unwrap(), b"THE-SAVE");
    }

    /// A journal as the engine leaves it, last written at `time` (seconds since 1970).
    fn journal_at(base: &Path, name: &str, time: u64, card: &str) -> PathBuf {
        use tequila_journal::{file, kinds::KINDS};
        let folder = base.join("data").join(saves::TITLE).join("journal");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        let head = file::Head { began: time * 1000, level: 1, every: "every 1 s".into(), facts: vec![("card".into(), card.into())], ..Default::default() };
        let written = fs::File::create(&path).unwrap();
        file::Writer::new(&written, &head, KINDS).unwrap().flush().unwrap();
        written.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(time)).unwrap();
        path
    }

    #[test]
    fn a_report_has_the_journals_of_its_sessions() {
        let (temp, anonymizer) = player();
        let base = temp.path();
        let at = |time: &str| sessions::time_in(&format!("{DAY}{time}Z")).unwrap();
        // Of the crash, whose summary nobody wrote; of the good session before, with one; and of a day that is in no report.
        journal_at(base, "journal-b.tqj", at("30:05"), "RTX 4060");
        let good = journal_at(base, "journal-a.tqj", at("04:00"), "of jane doe");
        fs::write(good.with_extension("txt"), "\u{feff}It ran well for Jane Doe.\r\n").unwrap();
        fs::write(good.with_extension("mark-1.png"), "THE-PICTURE").unwrap();
        journal_at(base, "journal-0.tqj", at("04:00") - 86_400, "RTX 4060");

        let report = make_for(base, &anonymizer).unwrap();
        let files = opened(&path_of(base, &report.name).unwrap());
        let names: Vec<_> = files.keys().filter(|name| name.starts_with("journals/")).map(String::as_str).collect();
        assert_eq!(names, ["journals/session-2.tqj", "journals/session-2.txt", "journals/session-3.txt"]);
        let says = |name: &str| String::from_utf8_lossy(&files[name]).into_owned();
        assert!(says("journals/session-2.txt").contains("RTX 4060"), "{}", says("journals/session-2.txt"));
        assert_eq!(says("journals/session-3.txt"), "It ran well for <USER>.\n");
        let about: Value = serde_json::from_slice(&files["report.json"]).unwrap();
        let told = |n: usize| &about["sessions"][n]["journal"];
        assert!(told(0).is_null());
        assert_eq!((&told(1)["level"], &told(1)["whole"], &told(1)["left_out"]), (&json!(1), &json!("journals/session-2.tqj"), &Value::Null));
        assert_eq!((&told(2)["whole"], &told(2)["left_out"]), (&Value::Null, &json!("names the player")));
    }

    #[test]
    fn a_journal_that_is_too_large_leaves_its_summary() {
        let temp = tempfile::tempdir().unwrap();
        let path = journal_at(temp.path(), "journal-a.tqj", 1000, "RTX 4060");
        let folder = path.parent().unwrap();
        let take = |room| journal::for_report(folder, |time| time == 1000, room, |_| false).unwrap();
        assert!(take(1 << 20).whole.is_some());
        let small = take(1);
        assert!(small.whole.is_none() && small.summary.is_some() && small.left_out == Some("too large"));
        assert!(journal::for_report(folder, |time| time == 1, 1 << 20, |_| false).is_none());
        assert_eq!(journal::size(&temp.path().join("data")), path.metadata().unwrap().len());
        assert_eq!(journal::size(&temp.path().join("nowhere")), 0);
    }

    #[test]
    fn the_summary_says_which_version_the_last_session_ran() {
        let summary = "Tequila support bundle\nVersion: 1.0.1-rc2\nBuild id: new\nOS: windows\n";
        let session = |text: &str| Session { play: true, text: text.into(), ..Session::default() };
        let told = |session: Option<&Session>| with_last_session(summary, session, "1.0.1-rc2", &Anonymizer::new(None, None));
        let older = session("[launcher] Play \u{2022} x\n[launcher] Launcher 1.0.1-rc1 (9b288f8643a0-20261226000000) 2026-12-26T18:00:00Z\n");
        assert_eq!(
            told(Some(&older)),
            "Tequila support bundle\nVersion: 1.0.1-rc2\nBuild id: new\nLast game session ran: 1.0.1-rc1\nWarning: the last session ran 1.0.1-rc1, not this launcher's 1.0.1-rc2.\nOS: windows\n"
        );
        // The game's own word goes before the launcher's.
        let classic = session("[launcher] Launcher 1.0.1-rc2 (b) x\n[stderr] INFO tequila: tequila build version=\"1.0.0\" build=\"TEQUILA-BUILD-ID:14e6d25729b8-20261222202315;\"\n");
        assert!(told(Some(&classic)).contains("Last game session ran: 1.0.0 (build 14e6d25729b8-20261222202315)\nWarning:"));
        let same = session("[launcher] Launcher 1.0.1-rc2 (b) x\n");
        assert!(told(Some(&same)).contains("Last game session ran: 1.0.1-rc2\nOS:"));
        let native = session("[stdout] INFO tequila_pc::start: this version: cccccccccccc-20261226000000\n");
        assert!(told(Some(&native)).contains("Last game session ran: unknown version (build cccccccccccc-20261226000000)\nOS:"));
        assert_eq!(told(Some(&session("nothing\n"))), summary);
        assert_eq!(told(None), summary);
    }

    #[test]
    fn extra_runtime_and_mod_logs_are_collected_and_anonymized() {
        let (temp, anonymizer) = player();
        let base = temp.path();
        let native_dir = base.join("bin").join("native");
        let mfg_dir = base.join("bin").join("mfg");
        let game_dir = base.join("game");
        fs::create_dir_all(&native_dir).unwrap();
        fs::create_dir_all(&mfg_dir).unwrap();
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(native_dir.join("OptiScaler.log"), "OptiScaler v10 loaded for Jane Doe on JANES-RIG\n").unwrap();
        fs::write(native_dir.join("OptiScaler.ini"), "[FrameGen]\nFGInput=nvngxfg\n").unwrap();
        fs::write(mfg_dir.join("RTXMFG-Universal.json"), r#"{"multiplier":3,"xemfgStandalone":1}"#).unwrap();
        fs::write(mfg_dir.join("MFGUnlocker.log"), "MFG initialized\n").unwrap();
        fs::write(game_dir.join("vise.log"), "VISE started in C:\\Users\\Jane Doe\\game\n").unwrap();
        // Non-allowlisted file must never be included.
        fs::write(native_dir.join("secret-notes.txt"), "private secret\n").unwrap();

        let report = make_for(base, &anonymizer).unwrap();
        let files = opened(&path_of(base, &report.name).unwrap());
        for expected in [
            "extras/native/OptiScaler.log",
            "extras/native/OptiScaler.ini",
            "extras/mfg/RTXMFG-Universal.json",
            "extras/mfg/MFGUnlocker.log",
            "extras/game/vise.log",
        ] {
            assert!(files.contains_key(expected), "missing {expected}; got {:?}", files.keys().collect::<Vec<_>>());
        }
        assert!(!files.keys().any(|k| k.contains("secret-notes")));
        let opti = String::from_utf8_lossy(&files["extras/native/OptiScaler.log"]).to_lowercase();
        assert!(!opti.contains("jane") && !opti.contains("janes-rig"), "{opti}");
        let vise = String::from_utf8_lossy(&files["extras/game/vise.log"]).to_lowercase();
        assert!(!vise.contains("jane"), "{vise}");
    }

    #[test]
    fn a_first_start_without_anything_can_be_reported_too() {
        let temp = tempfile::tempdir().unwrap();
        let report = make_for(temp.path(), &Anonymizer::new(None, None)).unwrap();
        assert!(report.sessions.is_empty());
        assert_eq!(report.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["report.json", "summary.txt"]);
    }

    #[test]
    fn only_a_report_can_be_shown_and_old_ones_go() {
        let temp = tempfile::tempdir().unwrap();
        let reports = folder(temp.path());
        fs::create_dir_all(&reports).unwrap();
        for n in 10..25 {
            fs::write(reports.join(format!("{PREFIX}20261226-1000{n}.zip")), "x").unwrap();
        }
        fs::write(reports.join("mine.zip"), "x").unwrap();
        tidy(&reports);
        assert_eq!(fs::read_dir(&reports).unwrap().count(), MOST_REPORTS + 1);
        assert!(path_of(temp.path(), "tequila-report-20261226-100024.zip").is_ok());
        assert_eq!(report_name("0.8.3-rc1", "2026-12-29-071712"), "tequila-v0.8.3-rc1-report-2026-12-29-071712.zip");
        assert!(is_report("tequila-v0.8.3-rc1-report-2026-12-29-071712.zip"));
        assert!(is_report("tequila-v0.8.3-rc1-exp-report-2026-12-29-071712.zip"));
        for name in [
            "mine.zip",
            "tequila-report-20261226-100010.zip",
            r"..\..\x.zip",
            r"tequila-report-..\x.zip",
            "tequila-v..-report-20261226-100024.zip",
            r"tequila-v0.8.3\..-report-20261226-100024.zip",
        ] {
            assert!(path_of(temp.path(), name).is_err(), "{name}");
        }
    }

    #[test]
    fn copy_rejects_non_report_names() {
        let temp = tempfile::tempdir().unwrap();
        let reports = folder(temp.path());
        fs::create_dir_all(&reports).unwrap();
        fs::write(reports.join("mine.zip"), "x").unwrap();
        for name in ["mine.zip", r"..\..\x.zip", "tequila-report-20261226-100024.zip"] {
            assert!(copy(temp.path(), name).is_err(), "{name}");
        }
    }

    #[test]
    fn dropfiles_bytes_encodes_header_and_double_nul_utf16() {
        #[cfg(windows)]
        assert_eq!(std::mem::size_of::<windows::Win32::UI::Shell::DROPFILES>(), 20);
        let raw = Path::new(r"\\?\C:\Temp\tequila-report-20261226-120000.zip");
        let bytes = dropfiles_bytes(raw).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[0..4].try_into().unwrap()), 20);
        assert_eq!(i32::from_le_bytes(bytes[4..8].try_into().unwrap()), 0);
        assert_eq!(i32::from_le_bytes(bytes[8..12].try_into().unwrap()), 0);
        assert_eq!(i32::from_le_bytes(bytes[12..16].try_into().unwrap()), 0);
        assert_eq!(i32::from_le_bytes(bytes[16..20].try_into().unwrap()), 1);
        let units: Vec<u16> = bytes[20..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let expected: Vec<u16> = r"C:\Temp\tequila-report-20261226-120000.zip".encode_utf16().chain([0, 0]).collect();
        assert_eq!(units, expected);
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "writes to the system clipboard"]
    fn copy_report_puts_hdrop_on_clipboard() {
        use windows::Win32::System::{
            DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard},
            Memory::{GlobalLock, GlobalUnlock},
            Ole::CF_HDROP,
        };
        let temp = tempfile::tempdir().unwrap();
        let reports = folder(temp.path());
        fs::create_dir_all(&reports).unwrap();
        let name = "tequila-report-20261226-120000.zip";
        let path = reports.join(name);
        fs::write(&path, b"PK").unwrap();
        copy(temp.path(), name).unwrap();
        unsafe {
            OpenClipboard(None).unwrap();
            let handle = GetClipboardData(CF_HDROP.0 as u32).unwrap();
            let hglobal = windows::Win32::Foundation::HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u8;
            assert!(!ptr.is_null());
            let offset = u32::from_le_bytes(std::slice::from_raw_parts(ptr, 4).try_into().unwrap()) as usize;
            let wide = ptr.add(offset).cast::<u16>();
            let mut len = 0;
            while *wide.add(len) != 0 {
                len += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(wide, len));
            let _ = GlobalUnlock(hglobal);
            let _ = CloseClipboard();
            let expected = std::path::absolute(&path).unwrap();
            let expected = expected.to_str().unwrap().strip_prefix(r"\\?\").unwrap_or(expected.to_str().unwrap());
            assert_eq!(text, expected);
        }
    }

    /// `TEQUILA_REPORT_BASE=<the launcher's folder> cargo test -- --ignored make_a_real_report --nocapture`: reads that
    /// folder and writes the report into a temporary one.
    #[test]
    #[ignore = "reads a real launcher's folder named by TEQUILA_REPORT_BASE"]
    fn make_a_real_report() {
        let from = PathBuf::from(std::env::var("TEQUILA_REPORT_BASE").expect("TEQUILA_REPORT_BASE"));
        let base = std::env::temp_dir().join("tequila-report-test");
        fs::create_dir_all(base.join("logs")).unwrap();
        let _ = fs::copy(from.join("launcher-config.json"), base.join("launcher-config.json"));
        for entry in fs::read_dir(from.join("logs")).unwrap().flatten().filter(|entry| entry.file_name().to_string_lossy().ends_with(".log")) {
            let to = base.join("logs").join(entry.file_name());
            let _ = fs::remove_file(&to);
            fs::hard_link(entry.path(), &to).or_else(|_| fs::copy(entry.path(), &to).map(drop)).unwrap();
        }
        let hardware = crate::hardware::detect();
        let begun = std::time::Instant::now();
        let report = make(&Request {
            base: &base,
            hardware: &hardware,
            pc: &pcinfo::look(&hardware, &base),
            launch_env: &[],
            build_id: env!("TEQUILA_BUILD_ID"),
            checks: Vec::new(),
            anonymizer: &Anonymizer::from_env(),
        })
        .unwrap();
        println!("{} KB in {:?}: {}", report.size >> 10, begun.elapsed(), folder(&base).join(&report.name).display());
        for file in &report.files {
            println!("{:>9} {}", file.size, file.name);
        }
    }
}
