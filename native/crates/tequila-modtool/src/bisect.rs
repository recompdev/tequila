//! Finds the mods behind a failure by delta debugging, over several starts of the game.
//!
//! The candidates are grouped into units that are switched together. Which unit set to try next is worked out anew from the verdicts
//! given so far, so the saved state is just the units and that list. A unit that is switched off has its files moved to
//! `ModLibrary/bisect-held/`; nothing is deleted or overwritten. The state is saved before any file moves, and every command first
//! puts the files where the state says they belong, which finishes a move that was interrupted.
//!
//! Commands that change something hold a lock, so only one runs at a time, and no path they use below the root may be a link.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use larp_modman::manifest::ManifestV2;

use crate::json::{self, Value, obj, strings};
use crate::{install, manifest, pe};

const STATE: &str = "ModLibrary/bisect.json";
const MAX_STATE: u64 = 16 * 1024 * 1024;
const PACKAGES: &str = "native/packages";
const UNTESTED: &str = "native/packages folders are not tested by bisect";
const HELD: &str = "ModLibrary/bisect-held";
/// Held open while a command changes something. It stays on disk: the open handle is the lock, not the file.
const LOCK: &str = "ModLibrary/.modtool.lock";

/// Where mods are looked for. Hosts and proxy DLLs in these folders stay as they are.
const FOLDERS: [&str; 6] = [
    "mods",
    "plugins",
    "scripts",
    "native/mods",
    "native/plugins",
    "native/scripts",
];
/// How far below a `plugins` folder mods are looked for.
const PLUGIN_DEPTH: usize = 8;
const PENDING: &str = "ModLibrary/pending.json";
const HOSTS: [&str; 7] = [
    "vicehook.dll",
    "vise_core.dll",
    "xinput1_4.dll",
    "dxgi.dll",
    "winmm.dll",
    "version.dll",
    "dinput8.dll",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Fail,
    Pass,
    Unsure,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Fail => "fail",
            Verdict::Pass => "pass",
            Verdict::Unsure => "unsure",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Verdict::Fail, Verdict::Pass, Verdict::Unsure]
            .into_iter()
            .find(|v| v.name() == name)
    }
}

/// The indices of the units to have switched on.
pub type Set = Vec<usize>;

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Test(Set),
    /// The smallest set that still fails. Empty: it fails with every unit off.
    Found {
        culprits: Set,
        uncertain: bool,
    },
    /// The failure did not show with every unit on.
    NotReproduced,
}

/// What to do next. A set answered `unsure` is tried once more, and counts as passing the second time.
pub fn next_step(units: usize, history: &[(Set, Verdict)]) -> Step {
    let mut answers: HashMap<&[usize], Verdict> = HashMap::new();
    let mut unsure: HashMap<&[usize], usize> = HashMap::new();
    let mut uncertain = false;
    for (set, verdict) in history {
        if *verdict == Verdict::Unsure {
            let n = unsure.entry(set).or_default();
            *n += 1;
            if *n >= 2 {
                uncertain = true;
                answers.entry(set).or_insert(Verdict::Pass);
            }
        } else {
            answers.insert(set, *verdict);
        }
    }
    let fails = |set: &[usize]| match answers.get(set) {
        Some(v) => Ok(*v == Verdict::Fail),
        None => Err(Step::Test(set.to_vec())),
    };
    ddmin(units, fails).map_or_else(
        |step| step,
        |found| match found {
            Some(culprits) => Step::Found {
                culprits,
                uncertain,
            },
            None => Step::NotReproduced,
        },
    )
}

/// Zeller's ddmin. `Err` is the set whose answer is not known yet.
fn ddmin(
    units: usize,
    fails: impl Fn(&[usize]) -> Result<bool, Step>,
) -> Result<Option<Set>, Step> {
    // With everything off first: if it still fails, no unit is the cause.
    if fails(&[])? {
        return Ok(Some(Vec::new()));
    }
    let all: Set = (0..units).collect();
    let mut set = all.clone();
    let mut parts = 2;
    'narrow: while set.len() > 1 {
        parts = parts.min(set.len());
        let chunks: Vec<Set> = (0..parts)
            .map(|i| set[i * set.len() / parts..(i + 1) * set.len() / parts].to_vec())
            .collect();
        for chunk in &chunks {
            if fails(chunk)? {
                set = chunk.clone();
                parts = 2;
                continue 'narrow;
            }
        }
        if parts > 2 {
            for chunk in &chunks {
                let rest: Set = set.iter().copied().filter(|u| !chunk.contains(u)).collect();
                if fails(&rest)? {
                    set = rest;
                    parts = (parts - 1).max(2);
                    continue 'narrow;
                }
            }
        }
        if parts >= set.len() {
            break;
        }
        parts *= 2;
    }
    // Every smaller set was seen to fail. The full one has only been assumed to.
    if set == all && (set.is_empty() || !fails(&set)?) {
        return Ok(None);
    }
    Ok(Some(set))
}

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub active: bool,
    /// Files per unit, relative to the root.
    pub units: Vec<Vec<String>>,
    /// Mod files that were already switched off, which the bisector does not touch.
    pub off_before: Vec<String>,
    pub history: Vec<(Set, Verdict)>,
    /// Tells this bisect from an earlier one, whose run numbers start over. Absent in states saved by older versions.
    pub session: Option<String>,
}

/// The extensions of the mods the bisector moves out of a folder.
fn extensions_of(folder: &str) -> &'static [&'static str] {
    if folder.ends_with("scripts") {
        &["lua", "luau"]
    } else {
        &["dll", "asi"]
    }
}

pub(crate) fn state_path(path: &str) -> bool {
    !path.contains(['\\', ':', '\0'])
        && !path
            .split('/')
            .any(|p| p.is_empty() || p.ends_with(['.', ' ']))
        && FOLDERS.iter().any(|f| {
            path.strip_prefix(f).is_some_and(|r| r.starts_with('/'))
                && extensions_of(f).contains(&crate::scan::extension(path).as_str())
        })
}

/// Whether this is a symlink or, on Windows, any other reparse point (a junction, for one).
fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Refuses `relative` if a part of it that exists below `root` is a link. The root itself is the user's own choice.
fn no_links(root: &Path, relative: &str) -> Result<(), String> {
    let mut path = root.to_path_buf();
    let mut seen = Vec::new();
    for part in relative.split('/') {
        path.push(part);
        seen.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if is_link(&meta) => {
                return Err(format!(
                    "{} is a link or junction, which `bisect` does not follow; replace it with a real file or folder",
                    seen.join("/")
                ));
            }
            Ok(_) => {}
            Err(why) if why.kind() == io::ErrorKind::NotFound => break,
            Err(why) => return Err(format!("cannot look at {}: {why}", path.display())),
        }
    }
    Ok(())
}

/// Checks both places of every file that may be moved.
fn check_moves(root: &Path, state: &State) -> Result<(), String> {
    for file in state.units.iter().flatten() {
        no_links(root, file)?;
        no_links(root, &format!("{HELD}/{file}"))?;
    }
    Ok(())
}

/// Takes the lock, which lasts as long as the returned handle. Windows closes it when a process ends, however it ends.
pub(crate) fn lock(root: &Path) -> Result<fs::File, String> {
    no_links(root, LOCK)?;
    let cannot = |why: io::Error| format!("cannot lock {LOCK}: {why}");
    let busy = || {
        format!(
            "another copy of the mod tool is working in this folder ({LOCK} is in use); wait for it to finish, then try again"
        )
    };
    fs::create_dir_all(root.join("ModLibrary")).map_err(cannot)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const ERROR_SHARING_VIOLATION: i32 = 32;
        options.share_mode(FILE_SHARE_READ);
        options.open(root.join(LOCK)).map_err(|why| {
            if why.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
                busy()
            } else {
                cannot(why)
            }
        })
    }
    #[cfg(not(windows))]
    {
        let file = options.open(root.join(LOCK)).map_err(cannot)?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(fs::TryLockError::WouldBlock) => Err(busy()),
            Err(fs::TryLockError::Error(why)) => Err(cannot(why)),
        }
    }
}

/// A new file beside `target` that did not exist before, to be renamed over it.
fn create_temporary(target: &Path) -> io::Result<(PathBuf, fs::File)> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("no parent folder"))?;
    if is_link(&fs::symlink_metadata(parent)?) {
        return Err(io::Error::other("the folder is a link or junction"));
    }
    loop {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = target.with_extension(format!("json.{}-{time}-{next}.tmp", std::process::id()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
            Err(why) => return Err(why),
        }
    }
}

fn add_session(object: &mut Value, session: Option<&str>) {
    if let (Value::Obj(fields), Some(session)) = (object, session) {
        fields.push(("session".into(), json::str(session)));
    }
}

impl State {
    pub fn step(&self) -> Step {
        next_step(self.units.len(), &self.history)
    }

    fn to_json(&self) -> Value {
        let set = |set: &Set| Value::Arr(set.iter().map(|&u| Value::Int(u as i64)).collect());
        let mut out = obj([
            ("schema", Value::Int(1)),
            ("active", Value::Bool(self.active)),
            (
                "units",
                Value::Arr(self.units.iter().map(strings).collect()),
            ),
            ("off_before", strings(&self.off_before)),
            (
                "history",
                Value::Arr(
                    self.history
                        .iter()
                        .map(|(s, v)| obj([("on", set(s)), ("verdict", json::str(v.name()))]))
                        .collect(),
                ),
            ),
        ]);
        add_session(&mut out, self.session.as_deref());
        out
    }

    /// The state file is input too: a path in it that leads elsewhere is refused.
    fn from_json(value: &Value) -> Option<State> {
        let texts = |v: &Value| {
            v.as_arr()?
                .iter()
                .map(|s| s.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        };
        let units = value
            .get("units")?
            .as_arr()?
            .iter()
            .map(texts)
            .collect::<Option<Vec<_>>>()?;
        if value.get("schema")?.as_i64()? != 1 || !units.iter().flatten().all(|p| state_path(p)) {
            return None;
        }
        let history = value.get("history")?.as_arr()?.iter().map(|entry| {
            let on = entry.get("on")?.as_arr()?;
            let on = on
                .iter()
                .map(|u| {
                    usize::try_from(u.as_i64()?)
                        .ok()
                        .filter(|&u| u < units.len())
                })
                .collect::<Option<Set>>()?;
            Some((on, Verdict::parse(entry.get("verdict")?.as_str()?)?))
        });
        let history = history.collect::<Option<Vec<_>>>()?;
        Some(State {
            active: *value.get("active")? == Value::Bool(true),
            off_before: texts(value.get("off_before")?)?,
            units,
            history,
            session: value
                .get("session")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
    }
}

pub(crate) fn load(root: &Path) -> Result<Option<State>, String> {
    no_links(root, STATE)?;
    let cannot = |why: io::Error| format!("cannot read {STATE}: {why}");
    let file = match fs::File::open(root.join(STATE)) {
        Ok(file) => file,
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(cannot(why)),
    };
    let mut text = Vec::new();
    file.take(MAX_STATE + 1)
        .read_to_end(&mut text)
        .map_err(cannot)?;
    let damaged = |what: &str| {
        format!(
            "{STATE} is damaged{what}; switched-off mods are in {HELD}: move them back to the same paths below the game folder, then run `bisect stop` to clear the record"
        )
    };
    if text.len() as u64 > MAX_STATE {
        return Err(damaged(" (too large)"));
    }
    let text = String::from_utf8_lossy(&text);
    let state = json::parse(&text).ok().as_ref().and_then(State::from_json);
    state.map(Some).ok_or_else(|| damaged(""))
}

fn save(root: &Path, state: &State) -> Result<(), String> {
    no_links(root, STATE)?;
    let path = root.join(STATE);
    let write = || -> io::Result<()> {
        fs::create_dir_all(root.join("ModLibrary"))?;
        let (temporary, mut file) = create_temporary(&path)?;
        let written = file
            .write_all(state.to_json().pretty().as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        let renamed = written.and_then(|()| fs::rename(&temporary, &path));
        if renamed.is_err() {
            // Ours alone, so it can go; the error to report is the first one.
            let _ = fs::remove_file(&temporary);
        }
        renamed
    };
    write().map_err(|why| format!("cannot save {STATE}: {why}"))
}

/// What a pass over the files could not do.
#[derive(Default)]
struct Moved {
    /// Files that are on neither side.
    lost: Vec<String>,
    /// Files that are still on the wrong side.
    stuck: Vec<String>,
    /// Files that are on both sides.
    both: Vec<String>,
}

impl Moved {
    fn check(&self) -> Result<(), String> {
        let mut why = self.stuck.clone();
        why.extend(
            self.both.iter().map(|file| {
                format!("{file} is both in its folder and in {HELD}; keep the right one")
            }),
        );
        if why.is_empty() {
            return Ok(());
        }
        Err(format!(
            "{}. Every other file was moved; fix this, then run `bisect mark` again or `bisect stop`",
            why.join("; ")
        ))
    }
}

enum Move {
    Done,
    /// The file is on neither side.
    Lost,
    /// The file is on both sides, and neither was touched.
    Both,
}

/// Moves one file.
fn move_file(file: &str, from: &Path, to: &Path) -> Result<Move, String> {
    let exists = |p: &Path| {
        p.try_exists()
            .map_err(|why| format!("cannot look at {}: {why}", p.display()))
    };
    match (exists(from)?, exists(to)?) {
        (true, false) => {
            let parent = to.parent().ok_or("no parent folder")?;
            fs::create_dir_all(parent)
                .and_then(|()| fs::rename(from, to))
                .map_err(|why| format!("cannot move {file}: {why} (is the game still open?)"))?;
            Ok(Move::Done)
        }
        (true, true) => Ok(Move::Both),
        (false, true) => Ok(Move::Done),
        (false, false) => Ok(Move::Lost),
    }
}

/// Moves each file to its own place (unit on) or to the held folder (unit off). One that cannot be moved does not stop the
/// others. Safe to run again after a failure.
fn apply(root: &Path, state: &State, on: &[usize]) -> Result<Moved, String> {
    // All of them before the first move, so a link does not leave the job half done.
    check_moves(root, state)?;
    let mut moved = Moved::default();
    for (unit, files) in state.units.iter().enumerate() {
        for file in files {
            let (home, held) = (root.join(file), root.join(HELD).join(file));
            let (from, to) = if on.contains(&unit) {
                (held, home)
            } else {
                (home, held)
            };
            match move_file(file, &from, &to) {
                Ok(Move::Done) => {}
                Ok(Move::Both) => moved.both.push(file.clone()),
                Ok(Move::Lost) => moved.lost.push(format!(
                    "{file} is gone (removed or updated outside the bisector)"
                )),
                Err(why) => moved.stuck.push(why),
            }
        }
    }
    Ok(moved)
}

/// Whether no file of a unit sits on the wrong side.
fn in_place(root: &Path, state: &State, on: &[usize]) -> bool {
    state.units.iter().enumerate().all(|(unit, files)| {
        let wrong = |file: &String| {
            if on.contains(&unit) {
                root.join(HELD).join(file)
            } else {
                root.join(file)
            }
        };
        !files.iter().any(|file| wrong(file).exists())
    })
}

/// The files of one folder of mods, as `(relative path, switched off)`. Only `plugins` folders are searched below their top level
/// and `disabled` folders. A link inside is refused.
fn list(
    root: &Path,
    folder: &str,
    off: bool,
    depth: usize,
    out: &mut Vec<(String, bool)>,
) -> Result<(), String> {
    let entries = match fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(why) => return Err(format!("cannot list {folder}: {why}")),
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{folder}/{name}");
        let lower = name.to_ascii_lowercase();
        let disabled = lower == "disabled" || lower.ends_with(".disabled");
        let meta = entry
            .metadata()
            .map_err(|why| format!("cannot look at {path}: {why}"))?;
        if is_link(&meta) {
            return Err(format!(
                "{path} is a link or junction, which `bisect` does not follow; replace it with a real file or folder"
            ));
        }
        if kind.is_file() {
            out.push((path, off));
        } else if kind.is_dir() && (depth > 0 || disabled) && !name.eq_ignore_ascii_case("removed")
        {
            list(root, &path, off || disabled, depth.saturating_sub(1), out)?;
        }
    }
    Ok(())
}

fn depth_of(folder: &str) -> usize {
    if folder.ends_with("plugins") {
        PLUGIN_DEPTH
    } else {
        0
    }
}

/// The candidates, and the mod files already switched off.
fn candidates(root: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let mut on = Vec::new();
    let mut off = Vec::new();
    for folder in FOLDERS {
        let mut files = Vec::new();
        list(root, folder, false, depth_of(folder), &mut files)?;
        let wanted = extensions_of(folder);
        for (path, switched_off) in files {
            let lower = crate::scan::file_name(&path).to_ascii_lowercase();
            let host = HOSTS.contains(&lower.as_str())
                || (lower.starts_with("vise_") && lower.ends_with("_hook.dll"));
            if wanted.contains(&crate::scan::extension(&path).as_str()) && !host {
                let into = if switched_off { &mut off } else { &mut on };
                into.push(path);
            }
        }
    }
    on.sort_by_cached_key(|p| (p.to_ascii_lowercase(), p.clone()));
    off.sort();
    Ok((on, off))
}
/// Puts files that need one another into one unit: a DLL import between candidates, or a manifest `requires`.
fn group(root: &Path, files: &[String]) -> Vec<Vec<String>> {
    let mut parent: Vec<usize> = (0..files.len()).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut join = |a: usize, b: usize| {
        let (a, b) = (find(&mut parent, a), find(&mut parent, b));
        parent[a.max(b)] = a.min(b);
    };
    let named = |name: &str| {
        files
            .iter()
            .position(|f| crate::scan::file_name(f).eq_ignore_ascii_case(name))
    };
    for (i, file) in files.iter().enumerate() {
        if let Some(Ok(pe)) = fs::read(root.join(file))
            .ok()
            .as_deref()
            .and_then(pe::parse)
        {
            for import in &pe.imports {
                if let Some(j) = named(&import.dll) {
                    join(i, j);
                }
            }
        }
    }
    // A file and its copy below `native/` are one mod.
    for (i, file) in files.iter().enumerate() {
        let twin = |f: &String| {
            f.get(..7)
                .is_some_and(|start| start.eq_ignore_ascii_case("native/"))
                && f[7..].eq_ignore_ascii_case(file)
        };
        if let Some(j) = files.iter().position(twin) {
            join(i, j);
        }
    }
    let mut manifests = Vec::new();
    for folder in FOLDERS {
        let mut inside = Vec::new();
        // (One folder down too: a mod may keep its manifest in its own. A folder that cannot be listed has no say.)
        let _ = list(root, folder, false, depth_of(folder).max(1), &mut inside);
        for (path, off) in inside {
            let ours = crate::scan::file_name(&path)
                .to_ascii_lowercase()
                .ends_with("tequila.mod.json");
            if ours
                && !off
                && let Ok(text) = fs::read_to_string(root.join(&path))
            {
                manifests.extend(manifest::check_text(&text).manifest);
            }
        }
    } // The candidates a manifest owns, matched by file name.
    let owned: Vec<Vec<usize>> = manifests
        .iter()
        .map(|m| {
            m.files
                .iter()
                .filter_map(|f| named(crate::scan::file_name(&f.path)))
                .collect()
        })
        .collect();
    for (m, own) in manifests.iter().zip(&owned) {
        own.windows(2).for_each(|pair| join(pair[0], pair[1]));
        let Some(&first) = own.first() else { continue };
        for need in &m.requires {
            let answers = |o: &ManifestV2| {
                o.id.eq_ignore_ascii_case(&need.id)
                    || o.provides
                        .iter()
                        .any(|p| p.name.eq_ignore_ascii_case(&need.id))
            };
            let by_id = manifests
                .iter()
                .position(answers)
                .and_then(|at| owned[at].first().copied());
            if let Some(other) = by_id.or_else(|| named(&need.id)) {
                join(first, other);
            }
        }
    }
    let mut units: std::collections::BTreeMap<usize, Vec<String>> = Default::default();
    for (i, file) in files.iter().enumerate() {
        units
            .entry(find(&mut parent, i))
            .or_default()
            .push(file.clone());
    }
    units.into_values().collect()
}

fn describe(state: &State, set: &[usize]) -> String {
    set.iter()
        .map(|&u| format!("  {}\n", state.units[u].join(" + ")))
        .collect()
}

/// Puts the files where the current step wants them and says what the user has to do.
fn advance(root: &Path, state: &mut State) -> Result<String, String> {
    let step = state.step();
    let all: Set = (0..state.units.len()).collect();
    let on = match &step {
        Step::Test(set) => set.clone(),
        _ => all.clone(),
    };
    // Checked before saving: a state that names a linked path could be neither finished nor stopped.
    check_moves(root, state)?;
    // Saved first: if a move fails or the tool is killed, the next command finishes it.
    save(root, state)?;
    let moved = apply(root, state, &on)?;
    moved.check()?;
    let mut lines: String = moved
        .lost
        .iter()
        .map(|w| format!("Warning: {w}\n"))
        .collect();
    if has_packages(root) {
        lines.push_str(&format!("Warning: {UNTESTED}\n"));
    }
    let text = match step {
        Step::Test(set) => {
            let off: BTreeSet<usize> = all.into_iter().filter(|u| !set.contains(u)).collect();
            format!(
                "Run {}: {} of {} units on.\nOn:\n{}Off:\n{}Start tequila.exe directly (the launcher's Play may treat held files as deleted), \
                 then run `bisect mark --verdict fail|pass|unsure`.\n",
                state.history.len() + 1,
                set.len(),
                state.units.len(),
                describe(state, &set),
                describe(state, &off.into_iter().collect::<Vec<_>>()),
            )
        }
        done => {
            state.active = false;
            save(root, state)?;
            let result = match done {
                Step::Found {
                    culprits,
                    uncertain,
                } => {
                    let mut text = match culprits.len() {
                        0 => "It fails with every candidate off: the cause is not among these mods.\n".to_owned(),
                        1 => format!("Culprit:\n{}", describe(state, &culprits)),
                        2 => format!("These two fail together:\n{}", describe(state, &culprits)),
                        _ => format!("These fail together:\n{}", describe(state, &culprits)),
                    };
                    if uncertain {
                        text.push_str(
                            "Some runs were unsure, so treat this as a lead and confirm it.\n",
                        );
                    }
                    text
                }
                _ => "The failure did not show with every mod on; it may be intermittent.\n"
                    .to_owned(),
            };
            format!(
                "Finished after {} runs. All mods are back as they were.\n{result}",
                state.history.len()
            )
        }
    };
    lines.push_str(&text);
    Ok(lines)
}

fn running(root: &Path) -> Result<State, String> {
    load(root)?
        .filter(|s| s.active)
        .ok_or_else(|| "no bisect is running; use `bisect start`".to_owned())
}

/// Files must not move under a running game.
fn game_closed(root: &Path) -> Result<(), String> {
    if install::game_running(root) {
        return Err("close the game before changing mods".into());
    }
    Ok(())
}

pub fn start(root: &Path) -> Result<String, String> {
    let _lock = lock(root)?;
    game_closed(root)?;
    no_links(root, HELD)?;
    if root.join(PENDING).exists() {
        return Err(format!(
            "pending_journal: {PENDING} shows an unfinished mod change; finish it in the launcher first"
        ));
    }
    if load(root)?.is_some_and(|s| s.active) {
        return Err("a bisect is already running; use `bisect status` or `bisect stop`".into());
    }
    if root.join(HELD).is_dir() && has_files(&root.join(HELD)) {
        return Err(format!("{HELD} still holds files; move them back first"));
    }
    let (on, off_before) = candidates(root)?;
    if on.is_empty() {
        return Err("no switched-on mods found to bisect".into());
    }
    if let Some(path) = on.iter().find(|p| !state_path(p)) {
        return Err(format!(
            "{path} has a name `bisect` cannot keep track of; rename it first"
        ));
    }
    let units = group(root, &on);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut state = State {
        active: true,
        units,
        off_before,
        history: Vec::new(),
        session: Some(format!("{time}-{}", std::process::id())),
    };
    advance(root, &mut state)
}

fn has_packages(root: &Path) -> bool {
    fs::read_dir(root.join(PACKAGES))
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_type().is_ok_and(|t| t.is_dir()))
}

fn has_files(dir: &Path) -> bool {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| !e.file_type().is_ok_and(|t| t.is_dir()) || has_files(&e.path()))
}

/// What `status` and `--json` answer.
#[derive(Debug, Default)]
pub struct Status {
    pub ok: bool,
    pub active: bool,
    /// The run to make now; once no bisect is active, the runs taken.
    pub run: usize,
    /// `none`, `test`, `found`, `not_reproduced` or `stopped`.
    pub step: &'static str,
    pub units: Vec<Vec<String>>,
    pub on: Vec<String>,
    pub off: Vec<String>,
    pub culprits: Vec<String>,
    pub uncertain: bool,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub session: Option<String>,
}

impl Status {
    pub fn to_json(&self) -> Value {
        let mut out = obj([
            ("schema", Value::Int(1)),
            ("ok", Value::Bool(self.ok)),
            ("active", Value::Bool(self.active)),
            ("run", Value::Int(self.run as i64)),
            ("step", json::str(self.step)),
            (
                "units",
                Value::Arr(self.units.iter().map(strings).collect()),
            ),
            ("on", strings(&self.on)),
            ("off", strings(&self.off)),
            ("culprits", strings(&self.culprits)),
            ("uncertain", Value::Bool(self.uncertain)),
            ("warnings", strings(&self.warnings)),
            ("error", self.error.as_ref().map_or(Value::Null, json::str)),
        ]);
        add_session(&mut out, self.session.as_deref());
        out
    }
}

/// Reads where the bisect stands. Never moves or writes a file.
pub fn report(root: &Path) -> Status {
    let mut status = Status {
        ok: true,
        step: "none",
        ..Default::default()
    };
    let state = match load(root) {
        Ok(Some(state)) => state,
        Ok(None) => return status,
        Err(why) => {
            status.ok = false;
            status.error = Some(why);
            return status;
        }
    };
    let files = |set: &[usize]| -> Vec<String> {
        set.iter()
            .flat_map(|&u| state.units[u].iter().cloned())
            .collect()
    };
    let all: Set = (0..state.units.len()).collect();
    let mut on = all.clone();
    status.active = state.active;
    status.session.clone_from(&state.session);
    if state.active && has_packages(root) {
        status.warnings.push(UNTESTED.to_owned());
    }
    status.run = state.history.len();
    match state.step() {
        Step::Test(set) if state.active => {
            status.step = "test";
            status.run += 1;
            if !in_place(root, &state, &set) {
                status.warnings.push(
                    "files are not where this run wants them (interrupted move); `bisect mark` finishes it without recording the verdict"
                        .to_owned(),
                );
            }
            on = set;
        }
        Step::Test(_) => status.step = "stopped",
        Step::Found {
            culprits,
            uncertain,
        } => {
            status.step = "found";
            status.culprits = files(&culprits);
            status.uncertain = uncertain;
        }
        Step::NotReproduced => status.step = "not_reproduced",
    }
    if state.active {
        for file in state.units.iter().flatten() {
            if !root.join(file).exists() && !root.join(HELD).join(file).exists() {
                status.warnings.push(format!(
                    "{file} is gone (removed or updated outside the bisector)"
                ));
            }
        }
    }
    status.on = files(&on);
    status.off = files(
        &all.into_iter()
            .filter(|u| !on.contains(u))
            .collect::<Vec<_>>(),
    );
    status.units = state.units;
    status
}

/// [`report`] in words. Read-only as well.
pub fn status(root: &Path) -> Result<String, String> {
    let status = report(root);
    if let Some(why) = status.error {
        return Err(why);
    }
    let listed =
        |files: &[String]| -> String { files.iter().map(|f| format!("  {f}\n")).collect() };
    let mut text: String = status
        .warnings
        .iter()
        .map(|w| format!("Warning: {w}\n"))
        .collect();
    if status.active {
        text.push_str(&format!(
            "Run {}.\nOn:\n{}Off:\n{}",
            status.run,
            listed(&status.on),
            listed(&status.off)
        ));
        text.push_str(if status.step == "test" {
            "Record it with `bisect mark --verdict fail|pass|unsure`.\n"
        } else {
            "The search is over; run `bisect stop` to put all mods back.\n"
        });
    } else if status.step == "none" {
        text.push_str("No bisect is running.\n");
    } else {
        text.push_str(&format!(
            "No bisect is running. The last one took {} runs.\n",
            status.run
        ));
        if !status.culprits.is_empty() {
            text.push_str(&format!("It found:\n{}", listed(&status.culprits)));
        }
    }
    Ok(text)
}

/// `run`, if given, is the run the verdict is about: a stale one is refused.
pub fn mark(root: &Path, verdict: Verdict, run: Option<usize>) -> Result<String, String> {
    mark_session(root, verdict, run, None)
}

/// [`mark`] that also refuses a verdict meant for another bisect, told by its `session`.
pub(crate) fn mark_session(
    root: &Path,
    verdict: Verdict,
    run: Option<usize>,
    session: Option<&str>,
) -> Result<String, String> {
    let _lock = lock(root)?;
    game_closed(root)?;
    let mut state = running(root)?;
    if session.is_some() && session != state.session.as_deref() {
        return Err(
            "stale_run: the verdict is for another bisect; nothing was recorded".to_owned(),
        );
    }
    let current = state.history.len() + 1;
    if let Some(run) = run
        && run != current
    {
        return Err(format!(
            "stale_run: the verdict is for run {run}, the current run is {current}; nothing was recorded"
        ));
    }
    let Step::Test(set) = state.step() else {
        return advance(root, &mut state);
    };
    // A verdict counts only for a run made with the files in place; after an interrupted move, finish it and ask again.
    if !in_place(root, &state, &set) {
        let again = advance(root, &mut state)?;
        return Ok(format!(
            "A move had been interrupted, so this verdict was not recorded. Run again.\n{again}"
        ));
    }
    state.history.push((set, verdict));
    advance(root, &mut state)
}
pub fn stop(root: &Path) -> Result<String, String> {
    let _lock = lock(root)?;
    game_closed(root)?;
    let mut state = match running(root) {
        Ok(state) => state,
        // A damaged record can be cleared once nothing is held any more.
        Err(why) if why.contains("damaged") && !has_files(&root.join(HELD)) => {
            fs::remove_file(root.join(STATE))
                .map_err(|why| format!("cannot remove {STATE}: {why}"))?;
            return Ok(format!(
                "Removed the damaged {STATE}; {HELD} held no files.\n"
            ));
        }
        Err(why) => return Err(why),
    };
    let all: Set = (0..state.units.len()).collect();
    let mut moved = apply(root, &state, &all)?;
    // A file recreated while it was held would never let the bisect end: it stays, and so does the held copy.
    let recreated = std::mem::take(&mut moved.both);
    // Still active while anything else is held, so that `stop` can be run again.
    moved.check()?;
    state.active = false;
    save(root, &state)?;
    let mut warnings: String = moved
        .lost
        .iter()
        .map(|w| format!("Warning: {w}\n"))
        .collect();
    for file in &recreated {
        warnings.push_str(&format!(
            "Warning: {file} was recreated while held; the new file stays and the old one is kept in {HELD}/{file}\n"
        ));
    }
    let end = if recreated.is_empty() {
        "All mods are back as they were."
    } else {
        "Move or delete the kept files before the next `bisect start`."
    };
    Ok(format!("{warnings}Stopped. {end}\n"))
}

/// A short account for bug reports.
pub fn summary(root: &Path) -> Value {
    match load(root) {
        Ok(Some(state)) => state.to_json(),
        Ok(None) => Value::Null,
        Err(why) => json::str(why),
    }
}

#[cfg(test)]
fn held_folder(root: &Path) -> PathBuf {
    root.join(HELD)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers each test as a game would whose failure needs all of `culprits`.
    fn drive(units: usize, culprits: &[usize]) -> (Step, usize) {
        let mut history = Vec::new();
        loop {
            match next_step(units, &history) {
                Step::Test(set) => {
                    let fail = culprits.iter().all(|c| set.contains(c));
                    history.push((set, if fail { Verdict::Fail } else { Verdict::Pass }));
                    assert!(history.len() < 300, "no convergence");
                }
                done => return (done, history.len()),
            }
        }
    }

    fn found(culprits: &[usize]) -> Step {
        Step::Found {
            culprits: culprits.to_vec(),
            uncertain: false,
        }
    }

    #[test]
    fn finds_one_culprit_by_halving() {
        for units in 1..40 {
            for culprit in 0..units {
                let (step, runs) = drive(units, &[culprit]);
                assert_eq!(step, found(&[culprit]));
                assert!(
                    runs <= 2 * units.ilog2() as usize + 4,
                    "{units}/{culprit}: {runs}"
                );
            }
        }
    }

    #[test]
    fn finds_an_interacting_pair() {
        for units in [2, 5, 16, 23] {
            for a in 0..units {
                for b in a + 1..units {
                    assert_eq!(drive(units, &[a, b]).0, found(&[a, b]), "{units}: {a},{b}");
                }
            }
        }
    }

    #[test]
    fn failure_without_mods_and_failure_that_does_not_show() {
        assert_eq!(drive(8, &[]).0, found(&[]));
        assert_eq!(drive(8, &[99]).0, Step::NotReproduced);
        assert_eq!(drive(1, &[99]).0, Step::NotReproduced);
    }

    #[test]
    fn unsure_is_asked_again_once() {
        let mut history = vec![(vec![], Verdict::Unsure)];
        assert_eq!(next_step(4, &history), Step::Test(vec![]));
        history.push((vec![], Verdict::Unsure));
        assert_eq!(next_step(4, &history), Step::Test(vec![0, 1]));
    }

    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Temp {
            let dir =
                std::env::temp_dir().join(format!("tq-modtool-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
        fn write(&self, path: &str, data: &[u8]) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const MODS: [&str; 5] = [
        "mods/a.dll",
        "mods/b.asi",
        "mods/c.dll",
        "plugins/d.asi",
        "scripts/e.lua",
    ];
    const FIXED: [&str; 3] = [
        "mods/ViceHook.dll",
        "mods/disabled/off.dll",
        "native/vise_core.dll",
    ];

    fn folder(name: &str) -> Temp {
        let temp = Temp::new(name);
        for path in MODS.iter().chain(&FIXED) {
            temp.write(path, path.as_bytes());
        }
        temp
    }

    fn intact(temp: &Temp) {
        for path in MODS.iter().chain(&FIXED) {
            assert_eq!(
                fs::read(temp.0.join(path)).unwrap(),
                path.as_bytes(),
                "{path}"
            );
        }
        assert!(!has_files(&held_folder(&temp.0)));
    }

    #[test]
    fn a_full_run_restores_everything() {
        let temp = folder("run");
        start(&temp.0).unwrap();
        let mut out = String::new();
        for _ in 0..50 {
            if !load(&temp.0).unwrap().unwrap().active {
                break;
            }
            let fail = temp.0.join("plugins/d.asi").exists();
            for path in FIXED {
                assert!(temp.0.join(path).exists(), "{path} moved");
            }
            let verdict = if fail { Verdict::Fail } else { Verdict::Pass };
            out = mark(&temp.0, verdict, None).unwrap();
        }
        assert!(out.contains("Culprit:\n  plugins/d.asi"), "{out}");
        intact(&temp);
    }

    #[test]
    fn stop_restores_even_after_an_interrupted_move() {
        let temp = folder("stop");
        start(&temp.0).unwrap();
        assert!(start(&temp.0).is_err());
        // As if the tool had been killed half way.
        fs::rename(
            held_folder(&temp.0).join("mods/a.dll"),
            temp.0.join("mods/a.dll"),
        )
        .unwrap();
        // Looking moves nothing.
        status(&temp.0).unwrap();
        assert!(temp.0.join("mods/a.dll").exists());
        assert!(!report(&temp.0).warnings.is_empty());
        let again = mark(&temp.0, Verdict::Pass, Some(1)).unwrap();
        assert!(again.contains("not recorded"), "{again}");
        assert!(!temp.0.join("mods/a.dll").exists());
        stop(&temp.0).unwrap();
        intact(&temp);
        assert!(mark(&temp.0, Verdict::Pass, None).is_err());
    }

    #[test]
    fn a_stale_run_is_refused() {
        let temp = folder("stale");
        start(&temp.0).unwrap();
        let why = mark(&temp.0, Verdict::Fail, Some(2)).unwrap_err();
        assert!(why.starts_with("stale_run"), "{why}");
        assert_eq!(report(&temp.0).run, 1);
        mark(&temp.0, Verdict::Pass, Some(1)).unwrap();
        let json = report(&temp.0).to_json();
        assert_eq!(json.get("run").and_then(Value::as_i64), Some(2));
        assert_eq!(json.get("schema").and_then(Value::as_i64), Some(1));
        stop(&temp.0).unwrap();
        intact(&temp);
    }

    #[test]
    fn a_pending_journal_stops_the_start() {
        let temp = folder("pending");
        temp.write(PENDING, b"{}");
        assert!(start(&temp.0).unwrap_err().starts_with("pending_journal"));
        intact(&temp);
    }

    #[test]
    fn nested_plugins_and_native_scripts_are_candidates() {
        let temp = Temp::new("nested");
        temp.write("plugins/a/b/deep.asi", b"1");
        temp.write("plugins/a/disabled/off.asi", b"2");
        temp.write("native/scripts/s.lua", b"3");
        temp.write("mods/sub/not.dll", b"4");
        let (on, off) = candidates(&temp.0).unwrap();
        assert_eq!(on, ["native/scripts/s.lua", "plugins/a/b/deep.asi"]);
        assert_eq!(off, ["plugins/a/disabled/off.asi"]);
    }

    #[test]
    fn dependants_move_together() {
        use crate::pe::sample::{Spec, build};
        let temp = Temp::new("group");
        temp.write("mods/base.dll", &build(&Spec::default()));
        temp.write(
            "mods/user.asi",
            &build(&Spec {
                imports: &[("BASE.dll", &["f"])],
                ..Default::default()
            }),
        );
        temp.write("mods/x.dll", b"x");
        temp.write("plugins/y.asi", b"y");
        temp.write(
            "mods/x.tequila.mod.json",
            br#"{"schema":2,"id":"xx","version":"1.0.0","engines":["native"],"files":[{"path":"x.dll","role":"native-mod"}],"requires":["y.asi"]}"#,
        );
        let (files, _) = candidates(&temp.0).unwrap();
        assert_eq!(
            group(&temp.0, &files),
            [
                vec!["mods/base.dll", "mods/user.asi"],
                vec!["mods/x.dll", "plugins/y.asi"]
            ]
        );
    }

    #[test]
    fn a_state_file_that_points_elsewhere_is_refused() {
        let temp = Temp::new("state");
        temp.write(STATE, br#"{"schema":1,"active":true,"units":[["mods/../../x.dll"]],"off_before":[],"history":[]}"#);
        assert!(load(&temp.0).is_err());
    }

    #[test]
    fn state_paths_are_mods_of_their_folder_only() {
        for good in [
            "mods/a.dll",
            "plugins/sub/b.ASI",
            "native/mods/c.dll",
            "scripts/d.lua",
            "native/scripts/e.luau",
        ] {
            assert!(state_path(good), "{good}");
        }
        for bad in [
            "mods/a.exe",
            "mods/a",
            "mods/a.lua",
            "plugins/a.json",
            "scripts/a.dll",
            "ModLibrary/a.dll",
        ] {
            assert!(!state_path(bad), "{bad}");
        }
    }

    #[test]
    fn a_held_lock_refuses_everyone_else() {
        let temp = folder("lock");
        let held = lock(&temp.0).unwrap();
        for result in [
            lock(&temp.0).map(drop),
            start(&temp.0).map(drop),
            mark(&temp.0, Verdict::Pass, None).map(drop),
            stop(&temp.0).map(drop),
        ] {
            let why = result.unwrap_err();
            assert!(why.starts_with("another copy"), "{why}");
        }
        intact(&temp);
        drop(held);
        // The file stays behind and can be locked again.
        assert!(temp.0.join(LOCK).is_file());
        lock(&temp.0).unwrap();
    }

    #[test]
    fn temporary_files_are_new_each_time_and_do_not_stay() {
        let temp = Temp::new("temporary");
        temp.write(STATE, b"old");
        temp.write("ModLibrary/bisect.json.tmp", b"someone else's");
        let target = temp.0.join(STATE);
        let (first, _) = create_temporary(&target).unwrap();
        let (second, _) = create_temporary(&target).unwrap();
        assert_ne!(first, second);
        fs::remove_file(first).unwrap();
        fs::remove_file(second).unwrap();
        let state = State {
            active: false,
            units: Vec::new(),
            off_before: Vec::new(),
            history: Vec::new(),
            session: None,
        };
        save(&temp.0, &state).unwrap();
        assert_eq!(load(&temp.0).unwrap(), Some(state));
        assert_eq!(
            fs::read(temp.0.join("ModLibrary/bisect.json.tmp")).unwrap(),
            b"someone else's"
        );
        assert_eq!(fs::read_dir(temp.0.join("ModLibrary")).unwrap().count(), 2);
    }

    /// Junctions, unlike symlinks, need no special rights.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        fs::create_dir_all(target).unwrap();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    #[cfg(windows)]
    #[test]
    fn junctions_are_refused() {
        let refused = |result: Result<String, String>| {
            let why = result.unwrap_err();
            assert!(why.contains("link or junction"), "{why}");
        };

        let temp = Temp::new("junction-library");
        temp.write("mods/a.dll", b"a");
        junction(&temp.0.join("ModLibrary"), &temp.0.join("elsewhere"));
        refused(start(&temp.0));
        assert!(!has_files(&temp.0.join("elsewhere")));

        let temp = Temp::new("junction-state");
        junction(
            &temp.0.join("ModLibrary").join("bisect.json"),
            &temp.0.join("elsewhere"),
        );
        refused(start(&temp.0));

        let temp = Temp::new("junction-held");
        temp.write("mods/a.dll", b"a");
        junction(
            &temp.0.join("ModLibrary").join("bisect-held"),
            &temp.0.join("elsewhere"),
        );
        refused(start(&temp.0));
        assert!(temp.0.join("mods/a.dll").is_file());

        // A candidate reached through a junction: nothing is saved or moved.
        let temp = Temp::new("junction-mods");
        temp.write("elsewhere/a.dll", b"a");
        junction(&temp.0.join("mods"), &temp.0.join("elsewhere"));
        refused(start(&temp.0));
        assert!(!temp.0.join(STATE).exists());
        assert!(temp.0.join("elsewhere/a.dll").is_file());

        // A junction that turns up below the held folder during a bisect.
        let temp = folder("junction-later");
        start(&temp.0).unwrap();
        let held = temp.0.join("ModLibrary").join("bisect-held");
        fs::rename(held.join("mods"), temp.0.join("elsewhere")).unwrap();
        junction(&held.join("mods"), &temp.0.join("elsewhere"));
        refused(stop(&temp.0));
        assert!(temp.0.join("elsewhere/a.dll").is_file());
    }

    #[test]
    fn a_native_mirror_is_one_unit() {
        let temp = Temp::new("mirror");
        temp.write("mods/a.dll", b"a");
        temp.write("native/mods/A.dll", b"a");
        temp.write("mods/b.dll", b"b");
        let (files, _) = candidates(&temp.0).unwrap();
        assert_eq!(
            group(&temp.0, &files),
            [vec!["mods/a.dll", "native/mods/A.dll"], vec!["mods/b.dll"]]
        );
    }

    #[test]
    fn stop_restores_the_rest_around_a_conflict() {
        let temp = folder("conflict");
        start(&temp.0).unwrap();
        temp.write("mods/a.dll", b"newer");
        let said = stop(&temp.0).unwrap();
        assert!(said.contains("mods/a.dll was recreated"), "{said}");
        for path in &MODS[1..] {
            assert!(temp.0.join(path).exists(), "{path}");
        }
        assert!(!load(&temp.0).unwrap().unwrap().active);
        assert_eq!(fs::read(temp.0.join("mods/a.dll")).unwrap(), b"newer");
        assert!(held_folder(&temp.0).join("mods/a.dll").is_file());
    }

    #[test]
    fn a_damaged_state_is_cleared_once_nothing_is_held() {
        let temp = Temp::new("clear");
        temp.write(STATE, b"{");
        temp.write("ModLibrary/bisect-held/mods/a.dll", b"a");
        assert!(stop(&temp.0).unwrap_err().contains("damaged"));
        fs::remove_file(held_folder(&temp.0).join("mods/a.dll")).unwrap();
        stop(&temp.0).unwrap();
        assert_eq!(load(&temp.0).unwrap(), None);
    }

    #[test]
    fn dot_disabled_folders_are_off() {
        let temp = Temp::new("dot-disabled");
        temp.write("plugins/.disabled/a.asi", b"1");
        temp.write("plugins/b.disabled/b.asi", b"2");
        temp.write("mods/.disabled/c.dll", b"3");
        let (on, off) = candidates(&temp.0).unwrap();
        assert!(on.is_empty(), "{on:?}");
        assert_eq!(off.len(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn a_junction_inside_a_mod_folder_is_refused() {
        let temp = Temp::new("junction-nested");
        temp.write("mods/a.dll", b"a");
        junction(
            &temp.0.join("plugins").join("sub"),
            &temp.0.join("elsewhere"),
        );
        let why = start(&temp.0).unwrap_err();
        assert!(why.contains("plugins/sub is a link or junction"), "{why}");
        assert!(!temp.0.join(STATE).exists());
    }

    #[test]
    fn a_damaged_or_oversized_state_is_refused() {
        let temp = Temp::new("damaged");
        temp.write(STATE, b"{\"schema\":1,");
        assert!(load(&temp.0).unwrap_err().contains("damaged"));
        temp.write(STATE, &vec![b' '; MAX_STATE as usize + 1]);
        assert!(load(&temp.0).unwrap_err().contains("too large"));
    }

    #[test]
    fn a_verdict_for_another_session_is_refused() {
        let temp = folder("session");
        start(&temp.0).unwrap();
        let why = mark_session(&temp.0, Verdict::Pass, Some(1), Some("old")).unwrap_err();
        assert!(why.starts_with("stale_run"), "{why}");
        let session = report(&temp.0).session.unwrap();
        mark_session(&temp.0, Verdict::Pass, Some(1), Some(&session)).unwrap();
        stop(&temp.0).unwrap();
        intact(&temp);
    }
}
