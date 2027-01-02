//! The desktop window of the mod tool: one page in the system webview.
//!
//! The page sends `{id, cmd, ...}` messages; each is answered on a worker thread, so the window never waits. Checks are run by starting
//! this program again with the matching subcommand, so the window and the command line always give the same answers.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};

use anyhow::{Result, anyhow};
use larp_modman::{DISABLED_DIR, DOT_DISABLED_DIR, is_disabled_dir};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebViewBuilder};

use crate::json::{self, Value, obj, strings};

const HTML: &str = include_str!("gui.html");

/// Folders whose `.dll`, `.asi`, `.lua` and `.luau` files may be switched on and off.
const TOGGLE_FOLDERS: [&str; 6] = [
    "mods",
    "plugins",
    "scripts",
    "native/mods",
    "native/plugins",
    "native/scripts",
];
const MODHOSTS: [&str; 4] = [
    "native/tequila-modhost.dll",
    "native/tequila_modhost.dll",
    "tequila-modhost.dll",
    "tequila_modhost.dll",
];

type Answer = Result<Value, String>;

#[derive(Default)]
struct Shared {
    root: Mutex<Option<PathBuf>>,
    /// Held while mod files are moved, so that two moves never overlap.
    moving: Mutex<()>,
}

impl Shared {
    fn root(&self) -> Result<PathBuf, String> {
        self.root
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or_else(|| "choose a Tequila folder first".to_owned())
    }

    fn set_root(&self, root: Option<PathBuf>) {
        *self.root.lock().unwrap_or_else(PoisonError::into_inner) = root;
    }
}

fn data_folder() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("tequila-modtool"))
}

fn remember(root: &Path) {
    if let Some(folder) = data_folder()
        && std::fs::create_dir_all(&folder).is_ok()
    {
        // Only a convenience: failing to save it costs one click next time.
        let _ = std::fs::write(
            folder.join("last-root.txt"),
            root.to_string_lossy().as_bytes(),
        );
    }
}

fn absolute(path: PathBuf) -> PathBuf {
    std::path::absolute(&path).unwrap_or(path)
}

/// The install holding this program: its own folder, or the one above a `tools` folder.
fn find_beside(exe: &Path) -> Option<PathBuf> {
    let has_game = |folder: &Path| folder.join("tequila.exe").is_file();
    let folder = exe.parent()?;
    if has_game(folder) {
        return Some(folder.to_owned());
    }
    folder
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("tools"))
        .then(|| folder.parent())
        .flatten()
        .filter(|parent| has_game(parent))
        .map(Path::to_owned)
}

/// The folder given, else the install holding this program, else the last one used.
fn resolve_initial_root(
    given: Option<PathBuf>,
    exe: Option<&Path>,
    saved: Option<PathBuf>,
) -> Option<PathBuf> {
    given
        .filter(|p| p.is_dir())
        .or_else(|| exe.and_then(find_beside))
        .or_else(|| saved.filter(|p| p.is_dir()))
        .map(absolute)
}

/// The folder given, else the install holding this program, else the last one used.
fn initial_root(given: Option<PathBuf>) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok();
    let saved = data_folder()
        .and_then(|folder| std::fs::read_to_string(folder.join("last-root.txt")).ok())
        .map(|text| PathBuf::from(text.trim()));
    resolve_initial_root(given, exe.as_deref(), saved)
}

struct Output {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Output {
    fn failure(&self) -> String {
        let text = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        text.trim().to_owned()
    }
}

/// Runs this program with a subcommand. Arguments are passed as they are, with no shell in between.
fn cli(args: &[&std::ffi::OsStr]) -> Result<Output, String> {
    let exe = std::env::current_exe().map_err(|why| format!("cannot find this program: {why}"))?;
    let mut command = Command::new(exe);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let out = command
        .output()
        .map_err(|why| format!("cannot start the check: {why}"))?;
    Ok(Output {
        ok: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// A subcommand that prints JSON. A failing exit code with a document is still an answer (an invalid manifest).
fn cli_json(args: &[&std::ffi::OsStr]) -> Answer {
    let out = cli(args)?;
    json::parse(&out.stdout).map_err(|why| if out.ok { why } else { out.failure() })
}

fn answer_of(result: Answer) -> Value {
    match result {
        Ok(data) => obj([("data", data)]),
        Err(why) => obj([("error", json::str(why))]),
    }
}

/// The saved bisect, read directly so that looking at it never moves a file. An error if it is damaged.
fn bisect_state(root: &Path) -> Answer {
    crate::bisect::load(root)?;
    let path = root.join("ModLibrary/bisect.json");
    let saved = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| json::parse(&text).ok());
    let Some(saved) = saved else {
        return Ok(obj([
            ("active", Value::Bool(false)),
            ("runs", Value::Int(0)),
        ]));
    };
    let files: Vec<&str> = saved
        .get("units")
        .and_then(Value::as_arr)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_arr)
        .flatten()
        .filter_map(Value::as_str)
        // A path the bisector itself would refuse is not looked at.
        .filter(|file| crate::bisect::state_path(file))
        .collect();
    let held_folder = root.join("ModLibrary/bisect-held");
    let (held, enabled): (Vec<&str>, Vec<&str>) = files
        .into_iter()
        .partition(|file| held_folder.join(file).is_file());
    let runs = saved
        .get("history")
        .and_then(Value::as_arr)
        .map_or(0, <[Value]>::len);
    Ok(obj([
        (
            "active",
            Value::Bool(saved.get("active") == Some(&Value::Bool(true))),
        ),
        ("runs", Value::Int(runs as i64)),
        ("enabled", strings(enabled)),
        ("held", strings(held)),
    ]))
}

/// An error if the saved bisect cannot be read: then nothing may be moved.
fn bisecting(root: &Path) -> Result<bool, String> {
    Ok(crate::bisect::load(root)?.is_some_and(|state| state.active))
}

fn overview(root: Option<&Path>) -> Value {
    let Some(root) = root else {
        return obj([("root", Value::Null)]);
    };
    let found = MODHOSTS.iter().find_map(|rel| {
        let size = std::fs::metadata(root.join(rel))
            .ok()
            .filter(std::fs::Metadata::is_file)?
            .len();
        Some(obj([
            ("name", json::str(*rel)),
            ("size", Value::Int(size as i64)),
        ]))
    });
    let hosts = vec![found.unwrap_or_else(|| {
        obj([
            ("name", json::str("native/tequila-modhost.dll")),
            ("size", Value::Null),
        ])
    })];
    obj([
        ("root", json::str(root.to_string_lossy())),
        ("modhost", Value::Arr(hosts)),
    ])
}

fn choose_root(shared: &Shared, path: PathBuf) -> Answer {
    let path = absolute(path);
    if !path.is_dir() {
        return Err(format!("{} is not a folder", path.display()));
    }
    remember(&path);
    shared.set_root(Some(path.clone()));
    Ok(overview(Some(&path)))
}

/// Whether `folder` accepts toggled mod files: a top-level mod folder (or its `native/` twin),
/// or the `plugins`/`scripts` folder inside a `native/packages/<name>` package.
fn is_toggle_folder(folder: &str) -> bool {
    if TOGGLE_FOLDERS
        .iter()
        .any(|f| f.eq_ignore_ascii_case(folder))
    {
        return true;
    }
    let mut parts = folder.split('/');
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(n), Some(p), Some(pkg), Some(sub), None)
            if n.eq_ignore_ascii_case("native")
                && p.eq_ignore_ascii_case("packages")
                && !pkg.is_empty()
                && !is_disabled_dir(pkg)
                && !pkg.contains(['\\', ':', '\0'])
                && !matches!(pkg, "." | "..")
                && (sub.eq_ignore_ascii_case("plugins") || sub.eq_ignore_ascii_case("scripts"))
    )
}

/// Root loader libraries that may be switched on and off via `disabled/`.
const ROOT_LOADERS: [&str; 3] = ["vise_core.dll", "vicehook.dll", "xinput1_4.dll"];

/// Where a mod file goes when it is switched: into `disabled` beside it, or back out. Anything else is refused.
fn toggled(relative: &str) -> Option<String> {
    if !relative.contains('/') {
        let is_loader = ROOT_LOADERS
            .iter()
            .any(|name| name.eq_ignore_ascii_case(relative));
        return is_loader.then(|| format!("disabled/{relative}"));
    }
    let (folder, name) = relative.rsplit_once('/')?;
    if is_disabled_dir(folder)
        && ROOT_LOADERS
            .iter()
            .any(|loader| loader.eq_ignore_ascii_case(name))
    {
        return Some(name.to_owned());
    }
    if folder.eq_ignore_ascii_case("native")
        && ROOT_LOADERS
            .iter()
            .any(|loader| loader.eq_ignore_ascii_case(name))
    {
        return Some(format!("native/disabled/{name}"));
    }
    if folder
        .split_once('/')
        .is_some_and(|(above, last)| above.eq_ignore_ascii_case("native") && is_disabled_dir(last))
        && ROOT_LOADERS
            .iter()
            .any(|loader| loader.eq_ignore_ascii_case(name))
    {
        return Some(format!("native/{name}"));
    }
    let (folder, to_disabled) = match folder.rsplit_once('/') {
        Some((above, last)) if is_disabled_dir(last) => (above, false),
        _ => (folder, true),
    };
    let plain = !name.contains(['\\', ':', '\0']) && !name.ends_with(['.', ' ']);
    let code = matches!(
        crate::scan::extension(name).as_str(),
        "dll" | "asi" | "lua" | "luau"
    );
    let known = is_toggle_folder(folder);
    (plain && code && known).then(|| {
        if to_disabled {
            // A plugin loader's own convention for switched-off `.asi` files.
            let plugin = crate::scan::extension(name) == "asi"
                && crate::scan::file_name(folder).eq_ignore_ascii_case("plugins");
            let off = if plugin {
                DOT_DISABLED_DIR
            } else {
                DISABLED_DIR
            };
            format!("{folder}/{off}/{name}")
        } else {
            format!("{folder}/{name}")
        }
    })
}

fn is_package_path(path: &str) -> bool {
    path.get(..16)
        .is_some_and(|start| start.eq_ignore_ascii_case("native/packages/"))
}

fn is_enabled_path(path: &str) -> bool {
    let Some((folder, _)) = path.rsplit_once('/') else {
        return true;
    };
    !folder.rsplit('/').next().is_some_and(is_disabled_dir)
}

/// Where a switched-off copy of the enabled file `rel` may be.
fn switched_off(rel: &str) -> Vec<String> {
    if !is_enabled_path(rel) {
        return Vec::new();
    }
    let Some(off) = toggled(rel) else {
        return Vec::new();
    };
    let Some((folder, name)) = off.rsplit_once('/') else {
        return Vec::new();
    };
    let above = folder
        .rsplit_once('/')
        .map_or_else(String::new, |(above, _)| format!("{above}/"));
    [DISABLED_DIR, DOT_DISABLED_DIR]
        .iter()
        .map(|dir| format!("{above}{dir}/{name}"))
        .collect()
}

/// The same place on the other side of `native/`.
fn twin_of(path: &str) -> String {
    match path.get(..7) {
        Some(start) if start.eq_ignore_ascii_case("native/") => path[7..].to_owned(),
        _ => format!("native/{path}"),
    }
}

/// Checks that `from` is a file that can move to `to`.
fn movable(root: &Path, from: &str, to: &str) -> Result<(), String> {
    for path in [from, to] {
        let parts: Vec<String> = path.split('/').map(str::to_owned).collect();
        if crate::install::is_protected(&parts) {
            return Err(format!("{path} is protected; nothing was moved"));
        }
    }
    if !crate::install::destination(root, from)? {
        return Err(format!("{from}: there is no such file; nothing was moved"));
    }
    // A rename would replace a file already there.
    if crate::install::destination(root, to)? {
        return Err(format!("{to} already exists; nothing was moved"));
    }
    Ok(())
}

fn move_file(root: &Path, from: &str, to: &str) -> Result<(), String> {
    let target = root.join(to);
    let parent = target
        .parent()
        .ok_or_else(|| "no parent folder".to_owned())?;
    std::fs::create_dir_all(parent)
        .and_then(|()| std::fs::rename(root.join(from), &target))
        .map_err(|why| format!("cannot move {from}: {why}. Is the game still open?"))
}

/// Collects the move for `relative` and its identical `native/` mirror twin (if any).
fn plan_toggle(root: &Path, relative: &str) -> Result<Vec<(String, String)>, String> {
    let target = toggled(relative).ok_or_else(|| {
        "only .dll, .asi, .lua and .luau files in mods, plugins, scripts or packages can be switched"
            .to_owned()
    })?;
    movable(root, relative, &target)?;
    let mut moves = vec![(relative.to_owned(), target.clone())];
    if !is_package_path(relative) {
        let twin = twin_of(relative);
        if crate::install::destination(root, &twin)? {
            let read = |path: &str| {
                std::fs::read(root.join(path)).map_err(|why| format!("cannot read {path}: {why}"))
            };
            if read(relative)? != read(&twin)? {
                return Err(format!(
                    "{relative} and {twin} are different files; remove one first. Nothing was moved"
                ));
            }
            let to = twin_of(&target);
            movable(root, &twin, &to)?;
            moves.push((twin, to));
        }
    }
    Ok(moves)
}

fn apply_moves(root: &Path, moves: &[(String, String)]) -> Result<(), String> {
    let mut done: Vec<&(String, String)> = Vec::new();
    for pair in moves {
        if let Err(why) = move_file(root, &pair.0, &pair.1) {
            for prev in done.iter().rev() {
                if let Err(back) = move_file(root, &prev.1, &prev.0) {
                    return Err(format!("{why}; {} stays switched: {back}", prev.0));
                }
            }
            return Err(why);
        }
        done.push(pair);
    }
    Ok(())
}

fn toggle(shared: &Shared, relative: &str) -> Answer {
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    let _lock = crate::bisect::lock(&root)?;
    crate::install::bisect_guard(&root)?;
    if crate::install::game_running(&root) {
        return Err("close the game before switching mods".to_owned());
    }
    let moves = plan_toggle(&root, relative)?;
    let target = moves[0].1.clone();
    apply_moves(&root, &moves)?;
    Ok(json::str(target))
}

fn toggle_many(shared: &Shared, paths: &[String], enable: bool) -> Answer {
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    let _lock = crate::bisect::lock(&root)?;
    crate::install::bisect_guard(&root)?;
    if crate::install::game_running(&root) {
        return Err("close the game before switching mods".to_owned());
    }
    let mut moves: Vec<(String, String)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for relative in paths {
        if is_enabled_path(relative) == enable {
            continue;
        }
        for pair in plan_toggle(&root, relative)? {
            if seen.insert(pair.0.to_ascii_lowercase()) {
                moves.push(pair);
            }
        }
    }
    apply_moves(&root, &moves)?;
    Ok(Value::Int(moves.len() as i64))
}

fn verify_file(path: &Path) -> Answer {
    let name = path.to_string_lossy();
    let manifest = crate::scan::extension(&name) == "json"
        && crate::manifest::claims(&name, &crate::manifest::read_text(path).unwrap_or_default());
    let result = if manifest {
        cli_json(&["manifest-check".as_ref(), path.as_os_str()])?
    } else {
        cli_json(&["verify".as_ref(), path.as_os_str(), "--json".as_ref()])?
    };
    Ok(obj([
        ("path", json::str(name)),
        ("manifest", Value::Bool(manifest)),
        ("result", result),
    ]))
}
fn bisect(shared: &Shared, action: &str, run: Option<i64>) -> Answer {
    let root = shared.root()?;
    // Only reads, so it does not wait for a move in progress.
    if action == "state" {
        return Ok(obj([
            ("state", bisect_state(&root)?),
            ("text", json::str("")),
        ]));
    }
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    let mut args: Vec<std::ffi::OsString> = vec!["bisect".into()];
    match action {
        "start" | "stop" => args.push(action.into()),
        "fail" | "pass" | "unsure" => {
            args.extend(["mark", "--verdict", action].map(std::ffi::OsString::from));
            // A stale click is refused.
            if let Some(run) = run {
                args.extend(["--run".to_owned(), run.to_string()].map(std::ffi::OsString::from));
            }
        }
        _ => return Err("unknown bisect action".to_owned()),
    }
    args.extend(["--root".into(), root.clone().into_os_string()]);
    let args: Vec<&std::ffi::OsStr> = args.iter().map(AsRef::as_ref).collect();
    let out = cli(&args)?;
    if !out.ok {
        return Err(out.failure());
    }
    Ok(obj([
        ("state", bisect_state(&root)?),
        ("text", json::str(out.stdout)),
    ]))
}

/// Crash and hitch findings; each part carries its own error so that one failing does not hide the other.
fn diagnose(shared: &Shared, log: Option<PathBuf>) -> Answer {
    let root = shared.root()?;
    let log = log.unwrap_or_else(|| root.join("native").join("tequila-native.log"));
    let crashes = cli_json(&["crashes".as_ref(), root.as_os_str(), "--json".as_ref()]);
    let hitches = if log.is_file() {
        cli_json(&["hitch-check".as_ref(), log.as_os_str(), "--json".as_ref()])
    } else {
        Err(format!("no log at {}", log.display()))
    };
    Ok(obj([
        ("log", json::str(log.to_string_lossy())),
        ("crashes", answer_of(crashes)),
        ("hitches", answer_of(hitches)),
        ("mod_hitches", crate::hitch::host_mod_hitches(&root).0),
    ]))
}

fn open_folder(shared: &Shared) -> Answer {
    let root = shared.root()?;
    // By its full path, so that no other `explorer` is picked up.
    let windows = std::env::var_os("SystemRoot")
        .ok_or_else(|| "cannot open the folder: SystemRoot is not set".to_owned())?;
    Command::new(PathBuf::from(windows).join("explorer.exe"))
        .arg(&root)
        .spawn()
        .map_err(|why| format!("cannot open the folder: {why}"))?;
    Ok(Value::Null)
}

/// Writes beside the target and renames over it, so that a failure leaves no half file.
fn write_replacing(out: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut name = out.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = out.with_file_name(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let written = std::io::Write::write_all(&mut file, data).and_then(|()| file.sync_all());
    drop(file);
    let renamed = written.and_then(|()| std::fs::rename(&temporary, out));
    if renamed.is_err() {
        // Made just now; the error to report is the first one.
        let _ = std::fs::remove_file(&temporary);
    }
    renamed
}

fn export(shared: &Shared, out: &Path) -> Answer {
    let root = shared.root()?;
    let report = cli(&["report".as_ref(), root.as_os_str()])?;
    if !report.ok {
        return Err(report.failure());
    }
    // The save dialog has already asked about replacing a file.
    write_replacing(out, report.stdout.as_bytes())
        .map_err(|why| format!("cannot write {}: {why}", out.display()))?;
    Ok(json::str(out.to_string_lossy()))
}
/// The paths a request names.
fn requested_paths(request: &Value) -> Vec<PathBuf> {
    request
        .get("paths")
        .and_then(Value::as_arr)
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str)
        .map(PathBuf::from)
        .collect()
}

/// Runs the install command; a dry run only says what would happen. Only full paths are taken, so that none can be read as an option.
fn install(root: &Path, paths: &[PathBuf], dry_run: bool) -> Answer {
    if paths.is_empty() || !paths.iter().all(|path| path.is_absolute()) {
        return Err("choose mod files or a folder to add".to_owned());
    }
    let mut args: Vec<&std::ffi::OsStr> = vec!["install".as_ref()];
    args.extend(paths.iter().map(|path| path.as_os_str()));
    args.extend([std::ffi::OsStr::new("--root"), root.as_os_str()]);
    if dry_run {
        args.push("--dry-run".as_ref());
    }
    args.push("--json".as_ref());
    cli_json(&args)
}

fn preview_install(shared: &Shared, paths: Vec<PathBuf>) -> Answer {
    let root = shared.root()?;
    let plan = install(&root, &paths, true)?;
    let paths = paths
        .iter()
        .map(|path| json::str(path.to_string_lossy()))
        .collect();
    Ok(obj([
        ("root", json::str(root.to_string_lossy())),
        ("paths", Value::Arr(paths)),
        ("plan", plan),
    ]))
}

/// `previewed` is the folder the plan was shown for; nothing is installed into another.
fn apply_install(shared: &Shared, paths: &[PathBuf], previewed: Option<&str>) -> Answer {
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    if previewed != Some(root.to_string_lossy().as_ref()) {
        return Err("the game folder changed since the preview; add the mods again".to_owned());
    }
    if bisecting(&root)? {
        return Err("a bisect is running; stop it before adding mods".to_owned());
    }
    Ok(obj([("plan", install(&root, paths, false)?)]))
}
fn inspect_exe(path: &Path) -> Answer {
    if !path.is_absolute() {
        return Err("choose an installer".to_owned());
    }
    Ok(crate::exe_install::inspect(path)?.to_json())
}

/// `shown` is the folder the user agreed to; the installer is not run for another.
fn run_exe_installer(shared: &Shared, path: &Path, shown: Option<&str>) -> Answer {
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    if shown != Some(root.to_string_lossy().as_ref()) {
        return Err("the game folder changed; add the installer again".to_owned());
    }
    if !path.is_absolute() {
        return Err("choose an installer".to_owned());
    }
    let before = read_library_state(&root).ok();
    let mut result = crate::exe_install::run_and_track(&root, path)?;
    if !result.package_id.is_empty()
        && let Err(why) =
            record_modified(&root, before.as_ref(), &result.package_id, &result.modified)
    {
        result
            .warnings
            .push(format!("the changed files could not be recorded: {why}"));
    }
    Ok(result.to_json())
}

/// Notes in the package which files existed before its installer ran, keeping those of earlier runs.
fn record_modified(
    root: &Path,
    before: Option<&Value>,
    id: &str,
    modified: &[String],
) -> Result<(), String> {
    let _lock = crate::bisect::lock(root)?;
    let mut state = read_library_state(root)?;
    let mut all: std::collections::BTreeSet<String> =
        modified.iter().map(|rel| rel.to_lowercase()).collect();
    if let Some(earlier) = before.and_then(|state| installed(state, id).modified) {
        all.extend(earlier);
    }
    let Value::Obj(top) = &mut state else {
        return Err("ModLibrary/state.json is invalid".to_owned());
    };
    let package = top
        .iter_mut()
        .find(|(k, _)| k == "packages")
        .and_then(|(_, v)| match v {
            Value::Obj(packages) => packages.iter_mut().find(|(k, _)| k == id),
            _ => None,
        });
    let Some((_, Value::Obj(members))) = package else {
        return Err(format!("package '{id}' was not found in ModLibrary"));
    };
    members.retain(|(k, _)| k != "modified");
    members.push(("modified".to_owned(), strings(&all)));
    write_library_state(root, &state)
}

pub(crate) fn read_library_state(root: &Path) -> Result<Value, String> {
    let path = root.join("ModLibrary/state.json");
    let raw = std::fs::read_to_string(&path)
        .map_err(|why| format!("cannot read ModLibrary/state.json: {why}"))?;
    json::parse(&raw).map_err(|why| format!("ModLibrary/state.json is invalid: {why}"))
}

pub(crate) fn write_library_state(root: &Path, state: &Value) -> Result<(), String> {
    let dir = root.join("ModLibrary");
    let target = dir.join("state.json");
    let tmp = dir.join(format!("state.json.{}.tmp", std::process::id()));
    let data = state.to_compact();
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .and_then(|mut file| {
            use std::io::Write;
            file.write_all(data.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, &target));
    if let Err(why) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("cannot update ModLibrary/state.json: {why}"));
    }
    Ok(())
}

fn remove_empty_parents(root: &Path, rel: &str) {
    let stop_names = ["mods", "plugins", "scripts", "native", "packages"];
    let mut current = root.join(rel);
    while let Some(parent) = current.parent() {
        if parent == root || !parent.starts_with(root) {
            break;
        }
        let is_stop = parent
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| stop_names.iter().any(|s| s.eq_ignore_ascii_case(n)));
        if is_stop || std::fs::remove_dir(parent).is_err() {
            break;
        }
        current = parent.to_path_buf();
    }
}

fn package_files_from_state(state: &Value, id: &str) -> Result<Vec<(String, String)>, String> {
    let pkg = state
        .get("packages")
        .and_then(|p| p.get(id))
        .ok_or_else(|| format!("package '{id}' was not found in ModLibrary"))?;
    let Some(Value::Obj(entries)) = pkg.get("files") else {
        return Ok(Vec::new());
    };
    let mut out = Vec::with_capacity(entries.len());
    for (rel, val) in entries {
        let hash = val.as_str().unwrap_or_default().to_owned();
        out.push((rel.replace('\\', "/"), hash));
    }
    Ok(out)
}

fn shared_by_other_enabled(state: &Value, exclude_id: &str) -> std::collections::BTreeSet<String> {
    let mut shared = std::collections::BTreeSet::new();
    let Some(Value::Obj(pkgs)) = state.get("packages") else {
        return shared;
    };
    for (id, pkg) in pkgs {
        if id == exclude_id {
            continue;
        }
        if !matches!(pkg.get("enabled"), Some(Value::Bool(true))) {
            continue;
        }
        if let Some(Value::Obj(files)) = pkg.get("files") {
            for (rel, _) in files {
                shared.insert(rel.replace('\\', "/").to_lowercase());
            }
        }
    }
    shared
}

fn set_pkg_enabled_flag(state: &mut Value, id: &str, enable: bool) -> Result<(), String> {
    let Value::Obj(top) = state else {
        return Err("ModLibrary/state.json is invalid".to_owned());
    };
    let Some((_, Value::Obj(pkgs))) = top.iter_mut().find(|(k, _)| k == "packages") else {
        return Err("ModLibrary/state.json has no packages".to_owned());
    };
    let Some((_, Value::Obj(pkg))) = pkgs.iter_mut().find(|(k, _)| k == id) else {
        return Err(format!("package '{id}' was not found in ModLibrary"));
    };
    if let Some((_, val)) = pkg.iter_mut().find(|(k, _)| k == "enabled") {
        *val = Value::Bool(enable);
    } else {
        pkg.push(("enabled".to_owned(), Value::Bool(enable)));
    }
    Ok(())
}

fn remove_pkg_from_state(state: &mut Value, id: &str) -> Result<(), String> {
    let Value::Obj(top) = state else {
        return Err("ModLibrary/state.json is invalid".to_owned());
    };
    let Some((_, Value::Obj(pkgs))) = top.iter_mut().find(|(k, _)| k == "packages") else {
        return Err("ModLibrary/state.json has no packages".to_owned());
    };
    let before = pkgs.len();
    pkgs.retain(|(k, _)| k != id);
    if pkgs.len() == before {
        return Err(format!("package '{id}' was not found in ModLibrary"));
    }
    Ok(())
}

fn validate_rel_safe(root: &Path, rel: &str) -> Result<(), String> {
    let parts: Vec<String> = rel.split('/').map(str::to_owned).collect();
    if parts.is_empty()
        || parts.iter().any(|p| {
            p.is_empty()
                || matches!(p.as_str(), "." | "..")
                || p.contains(['\\', ':', '\0'])
                || p.ends_with(['.', ' '])
        })
    {
        return Err(format!("unsafe path in ModLibrary: {rel}"));
    }
    if crate::install::is_protected(&parts) {
        return Err(format!("{rel} is protected; nothing was changed"));
    }
    let _ = crate::install::destination(root, rel)?;
    Ok(())
}

/// SHA-256 of the file at `path`, or `None` if it cannot be read.
fn hash_of(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|data| crate::scan::sha256(&data))
}

fn matches_hash(path: &Path, hash: &str) -> bool {
    hash_of(path).is_some_and(|found| found.eq_ignore_ascii_case(hash))
}

/// Where the library keeps the copy of a file with this hash, if the hash is usable.
fn object_of(root: &Path, hash: &str) -> Option<PathBuf> {
    (hash.len() >= 4 && hash.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| root.join("ModLibrary/objects").join(&hash[..2]).join(hash))
}

/// Installer backups keep no copy of files above this size.
const INSTALLER_COPY_LIMIT: u64 = 32 * 1024 * 1024;

/// What an installer run changed, as far as the library knows it.
#[derive(Default)]
struct Installed {
    by_installer: bool,
    /// Files that existed before the installer ran; `None` if that was not recorded.
    modified: Option<Vec<String>>,
}

fn installed(state: &Value, id: &str) -> Installed {
    let Some(package) = state.get("packages").and_then(|p| p.get(id)) else {
        return Installed::default();
    };
    let version = package
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Installed {
        by_installer: package.get("manual") != Some(&Value::Bool(true))
            && matches!(
                crate::scan::extension(version).as_str(),
                "exe" | "bat" | "cmd"
            ),
        modified: package.get("modified").and_then(Value::as_arr).map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_lowercase)
                .collect()
        }),
    }
}

/// The installer backup folder that holds an earlier version of `rel`.
fn saved_original(root: &Path, rel: &str) -> Option<String> {
    std::fs::read_dir(root.join("ModLibrary/installer-backup"))
        .ok()?
        .flatten()
        .find(|entry| entry.path().join(rel).is_file())
        .map(|entry| {
            format!(
                "ModLibrary/installer-backup/{}",
                entry.file_name().to_string_lossy()
            )
        })
}

/// Why the file at `path`, recorded by a package as `rel`, must stay. `None`: it may be removed.
fn keep_reason(
    root: &Path,
    installed: &Installed,
    path: &str,
    rel: &str,
    hash: &str,
    need_backup: bool,
) -> Option<String> {
    let full = root.join(path);
    if !matches_hash(&full, hash) {
        return Some("it differs from what the package recorded".to_owned());
    }
    if need_backup && !object_of(root, hash).is_some_and(|object| matches_hash(&object, hash)) {
        return Some("its backup copy is missing or damaged".to_owned());
    }
    if installed.by_installer && saved_original(root, rel).is_none() {
        let modified = match &installed.modified {
            Some(list) => list.contains(&rel.to_lowercase()),
            // Without a record, a file too large to be copied may have existed before.
            None => std::fs::metadata(&full).is_ok_and(|m| m.len() > INSTALLER_COPY_LIMIT),
        };
        if modified {
            return Some("the installer may have changed it and no original was saved".to_owned());
        }
    }
    None
}

#[derive(Default)]
struct RemovalPlan {
    /// Files of the package, each with its recorded hash.
    files: Vec<(String, String)>,
    /// Switched-off copies of them.
    copies: Vec<String>,
    warnings: Vec<String>,
}

/// Decides what may be removed of a package. Nothing is changed here.
fn plan_removal(
    root: &Path,
    state: &Value,
    id: &str,
    need_backup: bool,
) -> Result<RemovalPlan, String> {
    let files = package_files_from_state(state, id)?;
    let shared_files = shared_by_other_enabled(state, id);
    let installed = installed(state, id);
    let own: std::collections::BTreeSet<String> =
        files.iter().map(|(rel, _)| rel.to_lowercase()).collect();
    let mut plan = RemovalPlan::default();
    for (rel, hash) in &files {
        if shared_files.contains(&rel.to_lowercase()) {
            continue;
        }
        if let Err(why) = validate_rel_safe(root, rel) {
            plan.warnings
                .push(format!("{rel} was left in place: {why}"));
            continue;
        }
        if root.join(rel).is_file() {
            if let Some(why) = keep_reason(root, &installed, rel, rel, hash, need_backup) {
                plan.warnings
                    .push(format!("{rel} was left in place: {why}"));
            } else {
                if installed.by_installer
                    && let Some(folder) = saved_original(root, rel)
                {
                    plan.warnings.push(format!(
                        "{rel} existed before the installer ran; an earlier version is in {folder}"
                    ));
                }
                plan.files.push((rel.clone(), hash.clone()));
            }
        }
        for off in switched_off(rel) {
            if shared_files.contains(&off.to_lowercase()) || !root.join(&off).is_file() {
                continue;
            }
            let why = validate_rel_safe(root, &off)
                .err()
                .or_else(|| keep_reason(root, &installed, &off, rel, hash, need_backup));
            match why {
                Some(why) => plan
                    .warnings
                    .push(format!("{off} was left in place: {why}")),
                None => plan.copies.push(off),
            }
        }
        if !is_package_path(rel) {
            let twin = twin_of(rel);
            if !own.contains(&twin.to_lowercase())
                && root.join(&twin).is_file()
                && !matches_hash(&root.join(&twin), hash)
            {
                plan.warnings.push(format!(
                    "{twin} differs from {rel} and was left in place; the game may still load it"
                ));
            }
        }
    }
    Ok(plan)
}

/// Puts removed files back from the library, and says which could not be.
fn restore(root: &Path, removed: &[(String, String)]) -> Vec<String> {
    removed
        .iter()
        .filter(|(rel, hash)| {
            !object_of(root, hash).is_some_and(|object| {
                let full = root.join(rel);
                full.parent()
                    .is_some_and(|parent| std::fs::create_dir_all(parent).is_ok())
                    && std::fs::copy(object, full).is_ok()
            })
        })
        .map(|(rel, _)| rel.clone())
        .collect()
}

fn with_missing(why: String, missing: Vec<String>) -> String {
    if missing.is_empty() {
        format!("{why}. The package was left as it was")
    } else {
        format!(
            "{why}. The package is incomplete, these files could not be put back: {}",
            missing.join(", ")
        )
    }
}

/// Removes the planned files and saves `state`. On failure the files are put back and the library is not changed.
fn remove_and_save(root: &Path, files: &[(String, String)], state: &Value) -> Result<(), String> {
    for (index, (rel, _)) in files.iter().enumerate() {
        if let Err(why) = std::fs::remove_file(root.join(rel)) {
            let why = format!("cannot remove {rel}: {why}. Is the game still open?");
            return Err(with_missing(why, restore(root, &files[..index])));
        }
    }
    write_library_state(root, state).map_err(|why| with_missing(why, restore(root, files)))
}

/// Removes the switched-off copies and emptied folders. Returns how many copies went.
fn clean_up(root: &Path, plan: &mut RemovalPlan) -> usize {
    let mut count = 0;
    for off in &plan.copies {
        match std::fs::remove_file(root.join(off)) {
            Ok(()) => {
                count += 1;
                remove_empty_parents(root, off);
            }
            Err(why) => plan.warnings.push(format!(
                "the switched-off copy {off} could not be removed: {why}"
            )),
        }
    }
    for (rel, _) in &plan.files {
        remove_empty_parents(root, rel);
    }
    count
}

/// Copies the package's files back. A file already there is never replaced.
fn restore_package(
    root: &Path,
    state: &Value,
    id: &str,
    files: &[(String, String)],
) -> Result<(), String> {
    let mut plan: Vec<(PathBuf, &str)> = Vec::with_capacity(files.len());
    let mut taken = Vec::new();
    for (rel, hash) in files {
        validate_rel_safe(root, rel)?;
        if crate::install::destination(root, rel)? {
            if !matches_hash(&root.join(rel), hash) {
                taken.push(rel.as_str());
            }
            continue;
        }
        let object = object_of(root, hash)
            .ok_or_else(|| format!("package '{id}' is missing backup data for {rel}"))?;
        if !object.is_file() {
            return Err(format!(
                "backup object missing for {rel}; cannot turn on '{id}'"
            ));
        }
        plan.push((object, rel));
    }
    if !taken.is_empty() {
        return Err(format!(
            "cannot turn on '{id}': other files are already at {}; move them away first. Nothing was changed",
            taken.join(", ")
        ));
    }
    let mut created: Vec<PathBuf> = Vec::new();
    let mut put = || -> Result<(), String> {
        for (object, rel) in &plan {
            let dest = root.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|why| format!("cannot create folder for {rel}: {why}"))?;
            }
            let tmp =
                dest.with_file_name(format!(".tq-pkg-{}-{}", std::process::id(), created.len()));
            let res = std::fs::copy(object, &tmp).and_then(|_| std::fs::rename(&tmp, &dest));
            if let Err(why) = res {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("cannot restore {rel}: {why}"));
            }
            created.push(dest);
        }
        write_library_state(root, state)
    };
    let result = put();
    if result.is_err() {
        for path in created.iter().rev() {
            let _ = std::fs::remove_file(path);
        }
    }
    result
}

fn set_library_package(shared: &Shared, id: &str, enable: bool) -> Answer {
    if id.is_empty() {
        return Err("choose a package".to_owned());
    }
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    let _lock = crate::bisect::lock(&root)?;
    crate::install::bisect_guard(&root)?;
    if crate::install::game_running(&root) {
        return Err("close the game before changing mods".to_owned());
    }
    let mut state = read_library_state(&root)?;
    let files = package_files_from_state(&state, id)?;
    if files.is_empty() {
        return Err(format!("package '{id}' has no recorded files"));
    }

    let mut warnings = Vec::new();
    if enable {
        let taken = shared_by_other_enabled(&state, id);
        if let Some((rel, _)) = files
            .iter()
            .find(|(rel, _)| taken.contains(&rel.to_lowercase()))
        {
            return Err(format!(
                "cannot turn on '{id}': {rel} belongs to another enabled package; turn that one off first"
            ));
        }
        set_pkg_enabled_flag(&mut state, id, true)?;
        restore_package(&root, &state, id, &files)?;
    } else {
        let mut plan = plan_removal(&root, &state, id, true)?;
        set_pkg_enabled_flag(&mut state, id, false)?;
        remove_and_save(&root, &plan.files, &state)?;
        clean_up(&root, &mut plan);
        warnings = plan.warnings;
    }
    Ok(obj([
        ("id", json::str(id)),
        ("enabled", Value::Bool(enable)),
        ("files", Value::Int(files.len() as i64)),
        ("warnings", strings(&warnings)),
    ]))
}

fn delete_library_package(shared: &Shared, id: &str) -> Answer {
    if id.is_empty() {
        return Err("choose a package".to_owned());
    }
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    let _lock = crate::bisect::lock(&root)?;
    crate::install::bisect_guard(&root)?;
    if crate::install::game_running(&root) {
        return Err("close the game before deleting mods".to_owned());
    }
    let mut state = read_library_state(&root)?;
    let mut plan = plan_removal(&root, &state, id, false)?;
    remove_pkg_from_state(&mut state, id)?;
    remove_and_save(&root, &plan.files, &state)?;
    let removed = plan.files.len() + clean_up(&root, &mut plan);
    Ok(obj([
        ("id", json::str(id)),
        ("removed", Value::Int(removed as i64)),
        ("warnings", strings(&plan.warnings)),
    ]))
}

fn delete_mod(shared: &Shared, relative: &str) -> Answer {
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    let _lock = crate::bisect::lock(&root)?;
    crate::install::bisect_guard(&root)?;
    if crate::install::game_running(&root) {
        return Err("close the game before deleting mods".to_owned());
    }
    validate_rel_safe(&root, relative)?;
    if !crate::install::destination(&root, relative)? {
        return Err(format!("{relative}: there is no such file"));
    }
    let mut targets = vec![relative.to_owned()];
    let mut warnings = Vec::new();
    if !is_package_path(relative) {
        let twin = twin_of(relative);
        if crate::install::destination(&root, &twin)? {
            let a = std::fs::read(root.join(relative)).map_err(|e| e.to_string())?;
            let b = std::fs::read(root.join(&twin)).map_err(|e| e.to_string())?;
            if a == b {
                targets.push(twin);
            } else {
                warnings.push(format!(
                    "{twin} differs from {relative} and was left in place; the game may still load it"
                ));
            }
        }
    }
    for rel in &targets {
        std::fs::remove_file(root.join(rel))
            .map_err(|why| format!("cannot delete {rel}: {why}. Is the game still open?"))?;
        remove_empty_parents(&root, rel);
    }
    Ok(obj([
        ("removed", Value::Int(targets.len() as i64)),
        ("warnings", strings(&warnings)),
    ]))
}

/// Folders, at the root or under `native/`, that a mod pack may be deleted from.
const PACK_FOLDERS: [&str; 5] = ["mods", "plugins", "scripts", "profiles", "packages"];

/// Loaders and programs that deleting a pack never takes, besides what is always protected.
const PACK_PROTECTED: [&str; 5] = [
    "tequila-modtool.exe",
    "vise_core.dll",
    "vicehook.dll",
    "xinput1_4.dll",
    "d3d12core.dll",
];

/// Endings of the root files that list what belongs to a pack.
const PACK_MANIFESTS: [&str; 3] = ["-fichiers.txt", "-files.txt", "-manifest.txt"];
const MAX_PACK_MANIFEST: u64 = 4 * 1024 * 1024;

/// Refuses anything but a plain, unprotected file path inside a mod folder, with no link on the way.
/// `Ok(true)`: the file is there.
fn pack_path(root: &Path, path: &str) -> Result<bool, String> {
    let refuse = |why: &str| Err(format!("{path}: {why}; nothing was deleted"));
    let parts: Vec<String> = path.split('/').map(str::to_owned).collect();
    let plain = parts.iter().all(|part| {
        let stem = part.split('.').next().unwrap_or_default().trim_end();
        let stem = stem.to_ascii_lowercase();
        let numbered = (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.chars().count() == 4
            && stem.ends_with(|c: char| c.is_ascii_digit() || "\u{b9}\u{b2}\u{b3}".contains(c));
        let device = matches!(
            stem.as_str(),
            "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
        );
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part.contains(['\\', ':', '<', '>', '"', '|', '?', '*'])
            && !part.chars().any(char::is_control)
            && !device
            && !numbered
    });
    if !plain {
        return refuse("not a plain relative path");
    }
    let skip = usize::from(parts[0].eq_ignore_ascii_case("native"));
    let inside = parts.len() > skip + 1
        && PACK_FOLDERS
            .iter()
            .any(|f| parts[skip].eq_ignore_ascii_case(f));
    if !inside {
        return refuse("not in a mod folder");
    }
    let name = parts[parts.len() - 1].to_ascii_lowercase();
    if crate::install::is_protected(&parts) || PACK_PROTECTED.contains(&name.as_str()) {
        return refuse("a protected file");
    }
    crate::install::destination(root, path).or_else(|why| refuse(&why))
}

/// One name for a file wherever it is: on either side of `native/`, switched on or off.
fn owner_key(path: &str) -> String {
    let lower = path.replace('\\', "/").to_lowercase();
    let mut parts: Vec<&str> = lower
        .strip_prefix("native/")
        .unwrap_or(&lower)
        .split('/')
        .collect();
    let name = parts.pop().unwrap_or_default();
    parts.retain(|part| !is_disabled_dir(part));
    parts.push(name);
    parts.join("/")
}

/// The files of the packages that the mod tool does not delete by hand.
fn managed_files(state: &Value) -> std::collections::BTreeSet<String> {
    let mut owned = std::collections::BTreeSet::new();
    let Some(Value::Obj(packages)) = state.get("packages") else {
        return owned;
    };
    for (_, package) in packages {
        if matches!(package.get("manual"), Some(Value::Bool(true))) {
            continue;
        }
        if let Some(Value::Obj(files)) = package.get("files") {
            owned.extend(files.iter().map(|(rel, _)| owner_key(rel)));
        }
    }
    owned
}

/// Takes deleted files out of the manual packages, and drops a package left with none.
fn forget_manual_files(
    root: &Path,
    state: &mut Value,
    removed: &std::collections::BTreeSet<String>,
) -> bool {
    let Value::Obj(top) = state else {
        return false;
    };
    let Some((_, Value::Obj(packages))) = top.iter_mut().find(|(k, _)| k == "packages") else {
        return false;
    };
    let mut changed = false;
    packages.retain_mut(|(_, package)| {
        let Value::Obj(members) = package else {
            return true;
        };
        if !members
            .iter()
            .any(|(k, v)| k == "manual" && *v == Value::Bool(true))
        {
            return true;
        }
        let Some((_, Value::Obj(files))) = members.iter_mut().find(|(k, _)| k == "files") else {
            return true;
        };
        let before = files.len();
        files.retain(|(rel, _)| !removed.contains(&owner_key(rel)) || root.join(rel).is_file());
        changed |= files.len() != before;
        files.len() == before || !files.is_empty()
    });
    changed
}

/// Removes the folders a deleted file leaves empty, but never a mod folder itself or `native/`.
fn remove_empty_folders(root: &Path, rel: &str) {
    let mut parts: Vec<&str> = rel.split('/').collect();
    parts.pop();
    while parts.len() > 1 && !(parts.len() == 2 && parts[0].eq_ignore_ascii_case("native")) {
        if std::fs::remove_dir(root.join(parts.join("/"))).is_err() {
            break;
        }
        parts.pop();
    }
}

/// Whether any place a listed file may be, switched on or off, still holds it.
fn still_there(root: &Path, line: &str) -> bool {
    let key = line.replace('\\', "/").to_lowercase();
    let key = key.strip_prefix("native/").unwrap_or(&key);
    let mut places = vec![key.to_owned()];
    for off in [DISABLED_DIR, DOT_DISABLED_DIR] {
        if let Some((top, rest)) = key.split_once('/') {
            places.push(format!("{top}/{off}/{rest}"));
        }
        if let Some((folder, name)) = key.rsplit_once('/') {
            places.push(format!("{folder}/{off}/{name}"));
        }
    }
    places.iter().any(|place| {
        root.join(place).symlink_metadata().is_ok()
            || root.join("native").join(place).symlink_metadata().is_ok()
    })
}

/// Removes the root list and version files of a `bundle:` pack once nothing they list is left.
fn remove_pack_lists(root: &Path, bundle_id: &str, warnings: &mut Vec<String>) -> usize {
    let Some(prefix) = bundle_id.strip_prefix("bundle:").filter(|p| !p.is_empty()) else {
        return 0;
    };
    let prefix = prefix.to_lowercase();
    let lists: Vec<String> = PACK_MANIFESTS
        .iter()
        .map(|end| format!("{prefix}{end}"))
        .collect();
    let version = format!("{prefix}-version.txt");
    let Ok(entries) = std::fs::read_dir(root) else {
        warnings.push("the folder cannot be read; the pack's list files were kept".to_owned());
        return 0;
    };
    // Only regular files found directly in the root are ever candidates.
    let found: Vec<(String, String)> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_owned();
            let lower = name.to_lowercase();
            (lists.contains(&lower) || lower == version).then_some((name, lower))
        })
        .collect();
    if !found.iter().any(|(_, lower)| lists.contains(lower)) {
        return 0;
    }
    let mut left = 0;
    for (name, lower) in &found {
        if !lists.contains(lower) {
            continue;
        }
        let path = root.join(name);
        let text = std::fs::metadata(&path)
            .ok()
            .filter(|meta| meta.len() <= MAX_PACK_MANIFEST)
            .and_then(|_| std::fs::read_to_string(&path).ok());
        let Some(text) = text else {
            warnings.push(format!(
                "{name} cannot be read; the pack's list files were kept"
            ));
            return 0;
        };
        left += text
            .lines()
            .map(|line| line.trim().trim_start_matches('\u{feff}'))
            .filter(|line| {
                !(line.is_empty()
                    || line.starts_with(['#', '/', '\\'])
                    || line.contains("..")
                    || line.contains(':'))
            })
            .filter(|line| {
                let lower = line.to_lowercase();
                !lists.contains(&lower) && lower != version && still_there(root, line)
            })
            .count();
    }
    if left > 0 {
        warnings.push(format!(
            "the pack's list files were kept because {left} listed file(s) remain"
        ));
        return 0;
    }
    let mut removed = 0;
    for (name, _) in &found {
        match std::fs::remove_file(root.join(name)) {
            Ok(()) => removed += 1,
            Err(why) => warnings.push(format!("cannot delete {name}: {why}")),
        }
    }
    removed
}

/// Deletes the files of a pack that no managed package owns. Every path is checked before anything is deleted.
fn delete_pack(shared: &Shared, name: &str, paths: &[String], bundle_id: Option<&str>) -> Answer {
    if paths.is_empty() {
        return Err(format!("{name}: there are no files to delete"));
    }
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    let _lock = crate::bisect::lock(&root)?;
    crate::install::bisect_guard(&root)?;
    if crate::install::game_running(&root) {
        return Err("close the game before deleting mods".to_owned());
    }
    let mut state = match root.join("ModLibrary/state.json").symlink_metadata() {
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => None,
        _ => Some(read_library_state(&root)?),
    };
    let owned = state.as_ref().map(managed_files).unwrap_or_default();

    let mut seen = std::collections::BTreeSet::new();
    let mut targets: Vec<&str> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for path in paths {
        let there = pack_path(&root, path)?;
        if !seen.insert(path.to_lowercase()) {
            continue;
        }
        if owned.contains(&owner_key(path)) {
            warnings.push(format!(
                "{path} belongs to a ModLibrary package and was kept"
            ));
            skipped.push(path.clone());
        } else if !there {
            warnings.push(format!("{path}: there is no such file"));
            skipped.push(path.clone());
        } else {
            targets.push(path);
        }
    }

    // Twins are compared while both copies are still there.
    let mut twins: Vec<String> = Vec::new();
    for path in &targets {
        let twin = twin_of(path);
        if is_package_path(path) || seen.contains(&twin.to_lowercase()) {
            continue;
        }
        match pack_path(&root, &twin) {
            Ok(false) => {}
            Ok(true) => match (
                std::fs::read(root.join(path)),
                std::fs::read(root.join(&twin)),
            ) {
                (Ok(a), Ok(b)) if a == b => twins.push(twin),
                _ => warnings.push(format!(
                    "{twin} differs from {path} and was left in place; the game may still load it"
                )),
            },
            Err(why) => warnings.push(format!("a twin was left in place: {why}")),
        }
    }

    let mut removed = 0;
    let mut gone = std::collections::BTreeSet::new();
    for rel in targets.into_iter().chain(twins.iter().map(String::as_str)) {
        if let Err(why) = std::fs::remove_file(root.join(rel)) {
            warnings.push(format!("cannot delete {rel}: {why}"));
            skipped.push(rel.to_owned());
            continue;
        }
        removed += 1;
        gone.insert(owner_key(rel));
        remove_empty_folders(&root, rel);
    }
    if let Some(state) = &mut state
        && forget_manual_files(&root, state, &gone)
        && let Err(why) = write_library_state(&root, state)
    {
        warnings.push(why);
    }
    if let Some(id) = bundle_id {
        removed += remove_pack_lists(&root, id, &mut warnings);
    }
    Ok(obj([
        ("removed", Value::Int(removed as i64)),
        ("skipped", strings(&skipped)),
        ("warnings", strings(&warnings)),
    ]))
}

fn remove_mod(shared: &Shared, relative: &str) -> Answer {
    let root = shared.root()?;
    let _moving = shared.moving.lock().unwrap_or_else(PoisonError::into_inner);
    if bisecting(&root)? {
        return Err("a bisect is running; stop it before removing mods".to_owned());
    }
    if relative.is_empty() || relative.starts_with('-') {
        return Err("choose a mod to remove".to_owned());
    }
    cli_json(&[
        "remove".as_ref(),
        relative.as_ref(),
        "--root".as_ref(),
        root.as_os_str(),
        "--json".as_ref(),
    ])
}

/// What a request does, with any dialog it needs already made (it has to be made on the window's thread).
fn handle(shared: &Shared, request: &Value, dialog: FileDialog) -> Answer {
    let text = |key: &str| request.get(key).and_then(Value::as_str);
    match text("cmd").unwrap_or_default() {
        "init" => Ok(overview(shared.root().ok().as_deref())),
        "browse" => match dialog.set_title("Choose the Tequila folder").pick_folder() {
            Some(path) => choose_root(shared, path),
            None => Ok(Value::Null),
        },
        "setRoot" => {
            let path = text("path").unwrap_or_default().trim().trim_matches('"');
            if path.is_empty() {
                return Err("type a folder path".to_owned());
            }
            choose_root(shared, PathBuf::from(path))
        }
        "scan" => {
            let root = shared.root()?;
            cli_json(&["scan".as_ref(), root.as_os_str(), "--json".as_ref()])
        }
        "toggle" => toggle(shared, text("path").unwrap_or_default()),
        "toggleMany" => {
            let paths = request
                .get("paths")
                .and_then(Value::as_arr)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let enable = matches!(request.get("enable"), Some(Value::Bool(true)));
            toggle_many(shared, &paths, enable)
        }
        "setLibraryPackage" => {
            let id = text("id").unwrap_or_default();
            let enable = matches!(request.get("enable"), Some(Value::Bool(true)));
            set_library_package(shared, id, enable)
        }
        "deleteLibraryPackage" => delete_library_package(shared, text("id").unwrap_or_default()),
        "deleteMod" => delete_mod(shared, text("path").unwrap_or_default()),
        "deletePack" => {
            let paths: Vec<String> = request
                .get("paths")
                .and_then(Value::as_arr)
                .unwrap_or_default()
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            delete_pack(
                shared,
                text("name").unwrap_or_default(),
                &paths,
                text("bundle_id"),
            )
        }
        "verify" => verify_file(&shared.root()?.join(text("path").unwrap_or_default())),
        "pickVerify" => match dialog
            .set_title("Choose a mod or a manifest")
            .add_filter("Mods and manifests", &["dll", "asi", "json"])
            .pick_file()
        {
            Some(path) => verify_file(&path),
            None => Ok(Value::Null),
        },
        "bisect" => bisect(
            shared,
            text("action").unwrap_or_default(),
            request.get("run").and_then(Value::as_i64),
        ),
        "diagnose" => diagnose(shared, text("log").map(PathBuf::from)),
        "pickLog" => match dialog
            .set_title("Choose a log")
            .add_filter("Logs", &["log", "txt"])
            .pick_file()
        {
            Some(path) => diagnose(shared, Some(path)),
            None => Ok(Value::Null),
        },
        "pickInstall" => match dialog
            .set_title("Choose mods to add")
            .add_filter(
                "Mods and archives",
                &[
                    "zip", "dll", "asi", "luau", "lua", "7z", "rar", "exe", "cmd", "bat", "pack",
                    "gfx",
                ],
            )
            .add_filter("All files", &["*"])
            .pick_files()
        {
            Some(paths) => preview_install(shared, paths),
            None => Ok(Value::Null),
        },
        "pickInstallFolder" => match dialog.set_title("Choose a mod folder to add").pick_folder() {
            Some(path) => preview_install(shared, vec![path]),
            None => Ok(Value::Null),
        },
        "previewInstall" => preview_install(shared, requested_paths(request)),
        "applyInstall" => apply_install(shared, &requested_paths(request), text("root")),
        "inspectExe" => inspect_exe(Path::new(text("path").unwrap_or_default())),
        "runExeInstaller" => run_exe_installer(
            shared,
            Path::new(text("path").unwrap_or_default()),
            text("root"),
        ),
        "removeMod" => remove_mod(shared, text("path").unwrap_or_default()),
        "openFolder" => open_folder(shared),
        "export" => match dialog
            .set_title("Export report")
            .set_file_name("tequila-modtool-report.json")
            .add_filter("JSON", &["json"])
            .save_file()
        {
            Some(path) => export(shared, &path),
            None => Ok(Value::Null),
        },
        _ => Err("unknown request".to_owned()),
    }
}

/// A panic on a worker thread still gives an answer, so that the page does not wait for ever.
fn guarded(work: impl FnOnce() -> Answer) -> Value {
    answer_of(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
            .unwrap_or_else(|_| Err("the check failed unexpectedly".to_owned())),
    )
}

/// The window's size and smallest size, both within the monitor.
fn window_sizes(monitor: Option<(f64, f64)>) -> ((f64, f64), (f64, f64)) {
    // Room for the taskbar and the title bar.
    let (width, height) = monitor.map_or((f64::MAX, f64::MAX), |(w, h)| (w - 20.0, h - 90.0));
    let fit = |w: f64, h: f64| (w.min(width), h.min(height));
    (fit(1280.0, 820.0), fit(960.0, 640.0))
}

/// Whether the window may close: while mod files are moving, only if the user insists.
fn may_close(shared: &Shared) -> bool {
    if !matches!(shared.moving.try_lock(), Err(TryLockError::WouldBlock)) {
        return true;
    }
    let answer = MessageDialog::new()
        .set_level(MessageLevel::Warning)
        .set_title("Tequila Mod Tool")
        .set_description("Mod files are still being moved. Close anyway?")
        .set_buttons(MessageButtons::YesNo)
        .show();
    answer == MessageDialogResult::Yes
}

/// Opens the window and returns only if it could not be opened; closing it ends the program.
pub fn run(root: Option<PathBuf>) -> Result<()> {
    let shared = Arc::new(Shared::default());
    shared.set_root(initial_root(root));

    let event_loop = EventLoopBuilder::<String>::with_user_event().build();
    let monitor = event_loop.primary_monitor().map(|monitor| {
        let size = monitor.size().to_logical::<f64>(monitor.scale_factor());
        (size.width, size.height)
    });
    let (size, smallest) = window_sizes(monitor);
    let window = WindowBuilder::new()
        .with_title("Tequila Mod Tool")
        .with_theme(Some(tao::window::Theme::Dark))
        .with_inner_size(LogicalSize::new(size.0, size.1))
        .with_min_inner_size(LogicalSize::new(smallest.0, smallest.1))
        // Shown once the page's view is there.
        .with_visible(false)
        .build(&event_loop)
        .map_err(|why| anyhow!("cannot open a window: {why}"))?;
    let window = Rc::new(window);

    let proxy = event_loop.create_proxy();
    let parent = Rc::clone(&window);
    let closing = Arc::clone(&shared);
    let (drop_shared, drop_proxy) = (Arc::clone(&shared), proxy.clone());
    // The webview's own data goes to the user's folder, not beside the program.
    let mut context = WebContext::new(data_folder().map(|f| f.join("webview")));
    let loaded = AtomicBool::new(false);
    let builder = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(HTML)
        .with_background_color((13, 15, 18, 255))
        // The page is the only document: a dropped file or a link must not replace it.
        .with_navigation_handler(move |url| {
            url == "about:blank"
                || (url.starts_with("data:") && !loaded.swap(true, Ordering::Relaxed))
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |message| {
            let Ok(request) = json::parse(message.body()) else {
                return;
            };
            let dialog = FileDialog::new().set_parent(&*parent);
            let (shared, proxy) = (Arc::clone(&shared), proxy.clone());
            std::thread::spawn(move || {
                let id = request.get("id").and_then(Value::as_i64).unwrap_or(0);
                let answer = guarded(|| handle(&shared, &request, dialog));
                let script = format!("window.__reply({id}, {});", answer.to_compact());
                // Fails only when the window is already closed.
                let _ = proxy.send_event(script);
            });
        })
        .with_drag_drop_handler(move |event| {
            // Sending fails only when the window is already closed.
            let send = |script: String| {
                let _ = drop_proxy.send_event(script);
            };
            match event {
                // Not on `Over`, which repeats with every move of the pointer.
                DragDropEvent::Enter { .. } => send("window.__dropHover(true);".to_owned()),
                DragDropEvent::Leave => send("window.__dropHover(false);".to_owned()),
                DragDropEvent::Drop { paths, .. } => {
                    send("window.__dropHover(false);".to_owned());
                    send("window.__dropStart();".to_owned());
                    let (shared, proxy) = (Arc::clone(&drop_shared), drop_proxy.clone());
                    std::thread::spawn(move || {
                        let answer = guarded(|| preview_install(&shared, paths));
                        let script = format!("window.__dropPreview({});", answer.to_compact());
                        let _ = proxy.send_event(script);
                    });
                }
                _ => {}
            }
            // Always handled here, so that a dropped file never replaces the page.
            true
        });
    // No reload, find or print keys: the page is an application.
    #[cfg(windows)]
    let builder = {
        use wry::WebViewBuilderExtWindows as _;
        builder.with_browser_accelerator_keys(false)
    };
    let webview = builder.build(&*window).map_err(|why| {
        anyhow!("cannot start the webview (is the WebView2 runtime installed?): {why}")
    })?;
    window.set_visible(true);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        // Both live as long as the loop does.
        let (_, _) = (&window, &context);
        match event {
            Event::UserEvent(script) => {
                if let Err(why) = webview.evaluate_script(&script) {
                    eprintln!("error: {why}");
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if may_close(&closing) {
                    *control_flow = ControlFlow::Exit;
                }
            }
            _ => {}
        }
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_mod_files_are_switched() {
        assert_eq!(
            toggled("mods/a.dll").as_deref(),
            Some("mods/disabled/a.dll")
        );
        assert_eq!(
            toggled("native/plugins/disabled/a.asi").as_deref(),
            Some("native/plugins/a.asi")
        );
        assert_eq!(
            toggled("scripts/a.lua").as_deref(),
            Some("scripts/disabled/a.lua")
        );
        assert_eq!(
            toggled("native/scripts/disabled/a.luau").as_deref(),
            Some("native/scripts/a.luau")
        );
        assert_eq!(
            toggled("native/packages/atm_mod/plugins/atm-mod.asi").as_deref(),
            Some("native/packages/atm_mod/plugins/.disabled/atm-mod.asi")
        );
        assert_eq!(
            toggled("native/packages/atm_mod/scripts/disabled/main.luau").as_deref(),
            Some("native/packages/atm_mod/scripts/main.luau")
        );
        assert_eq!(
            toggled("vise_core.dll").as_deref(),
            Some("disabled/vise_core.dll")
        );
        assert_eq!(
            toggled("disabled/ViceHook.dll").as_deref(),
            Some("ViceHook.dll")
        );
        assert_eq!(
            toggled("native/xinput1_4.dll").as_deref(),
            Some("native/disabled/xinput1_4.dll")
        );
        for bad in [
            "a.dll",
            "scripts/lib/helper.luau",
            "native/a.dll",
            "native/packages/disabled/plugins/a.asi",
            "native/packages/../plugins/a.asi",
            "mods/../a.dll",
            "../mods/a.dll",
            "mods/a.txt",
            "mods/..\\a.dll",
            "c:/mods/a.dll",
        ] {
            assert_eq!(toggled(bad), None, "{bad}");
        }
    }

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> (Temp, Shared) {
            let path =
                std::env::temp_dir().join(format!("tq-modtool-gui-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            let shared = Shared::default();
            shared.set_root(Some(path.clone()));
            (Temp(path), shared)
        }

        fn write(&self, path: &str, data: &[u8]) {
            let full = self.0.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, data).unwrap();
        }

        /// Stores a library object and returns its hash.
        fn object(&self, data: &[u8]) -> String {
            let hash = crate::scan::sha256(data);
            self.write(&format!("ModLibrary/objects/{}/{hash}", &hash[..2]), data);
            hash
        }

        fn has(&self, path: &str) -> bool {
            self.0.join(path).is_file()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn toggle_does_not_replace_a_file() {
        let (temp, shared) = Temp::new("existing");
        temp.write("mods/a.dll", b"new");
        temp.write("mods/disabled/a.dll", b"old");
        assert!(toggle(&shared, "mods/a.dll").is_err());
        assert!(temp.has("mods/a.dll"));
    }

    #[test]
    fn toggle_refuses_protected_files() {
        let (temp, shared) = Temp::new("protected");
        temp.write("mods/SDL3.dll", b"x");
        assert!(toggle(&shared, "mods/SDL3.dll").is_err());
        assert!(temp.has("mods/SDL3.dll"));
    }

    #[test]
    fn toggle_refuses_while_the_bisect_is_damaged() {
        let (temp, shared) = Temp::new("damaged");
        temp.write("mods/a.dll", b"x");
        temp.write("ModLibrary/bisect.json", b"{");
        assert!(toggle(&shared, "mods/a.dll").is_err());
        assert!(bisecting(&temp.0).is_err());
        assert!(temp.has("mods/a.dll"));
    }

    #[test]
    fn toggle_takes_the_identical_twin_along() {
        let (temp, shared) = Temp::new("twin");
        temp.write("mods/a.dll", b"same");
        temp.write("native/mods/a.dll", b"same");
        toggle(&shared, "mods/a.dll").unwrap();
        assert!(temp.has("mods/disabled/a.dll") && temp.has("native/mods/disabled/a.dll"));
        temp.write("mods/b.dll", b"one");
        temp.write("native/mods/b.dll", b"two");
        assert!(toggle(&shared, "mods/b.dll").is_err());
        assert!(temp.has("mods/b.dll") && temp.has("native/mods/b.dll"));
    }

    #[test]
    fn toggle_many_switches_scripts_and_packages_together() {
        let (temp, shared) = Temp::new("many");
        temp.write("scripts/real_guns.luau", b"a");
        temp.write("native/scripts/real_guns.luau", b"a");
        temp.write("native/packages/atm_mod/plugins/atm-mod.asi", b"b");
        temp.write("native/packages/atm_mod/scripts/main.luau", b"c");
        toggle_many(
            &shared,
            &[
                "scripts/real_guns.luau".into(),
                "native/packages/atm_mod/plugins/atm-mod.asi".into(),
                "native/packages/atm_mod/scripts/main.luau".into(),
            ],
            false,
        )
        .unwrap();
        assert!(temp.has("scripts/disabled/real_guns.luau"));
        assert!(temp.has("native/scripts/disabled/real_guns.luau"));
        assert!(temp.has("native/packages/atm_mod/plugins/.disabled/atm-mod.asi"));
        assert!(temp.has("native/packages/atm_mod/scripts/disabled/main.luau"));
        toggle_many(
            &shared,
            &[
                "scripts/disabled/real_guns.luau".into(),
                "native/packages/atm_mod/plugins/.disabled/atm-mod.asi".into(),
                "native/packages/atm_mod/scripts/disabled/main.luau".into(),
            ],
            true,
        )
        .unwrap();
        assert!(temp.has("scripts/real_guns.luau"));
        assert!(temp.has("native/scripts/real_guns.luau"));
        assert!(temp.has("native/packages/atm_mod/plugins/atm-mod.asi"));
        assert!(temp.has("native/packages/atm_mod/scripts/main.luau"));
    }

    #[test]
    fn library_package_enable_disable_and_delete() {
        let (temp, shared) = Temp::new("libpkg");
        let h1 = temp.object(b"mod-a");
        let h2 = temp.object(b"shared");
        temp.write("mods/shared.txt", b"shared");
        let state = format!(
            r#"{{"packages":{{"a":{{"id":"a","title":"Mod A","enabled":false,"files":{{"mods/a.dll":"{h1}","mods/shared.txt":"{h2}"}}}},"b":{{"id":"b","title":"Mod B","enabled":true,"files":{{"mods/shared.txt":"{h2}"}}}}}}}}"#
        );
        temp.write("ModLibrary/state.json", state.as_bytes());
        // A shares a file with the enabled B, so it cannot be turned on.
        assert!(set_library_package(&shared, "a", true).is_err());
        assert!(!temp.has("mods/a.dll"));
        // Enable A while B is off, then mark B enabled again.
        let b_on = r#""title":"Mod B","enabled":true"#;
        let b_off = r#""title":"Mod B","enabled":false"#;
        temp.write(
            "ModLibrary/state.json",
            state.replace(b_on, b_off).as_bytes(),
        );
        set_library_package(&shared, "a", true).unwrap();
        assert!(temp.has("mods/a.dll") && temp.has("mods/shared.txt"));
        let mut both = read_library_state(&temp.0).unwrap();
        set_pkg_enabled_flag(&mut both, "b", true).unwrap();
        write_library_state(&temp.0, &both).unwrap();
        // Disable A: shared file owned by enabled B stays!
        set_library_package(&shared, "a", false).unwrap();
        assert!(!temp.has("mods/a.dll"));
        assert!(temp.has("mods/shared.txt"));
        // Delete A from ModLibrary completely
        delete_library_package(&shared, "a").unwrap();
        let after = read_library_state(&temp.0).unwrap();
        assert!(after.get("packages").unwrap().get("a").is_none());
        assert!(temp.has("mods/shared.txt"));
    }

    fn library(temp: &Temp, extra: &str, enabled: bool, files: &[(&str, &str)]) {
        let files: Vec<String> = files
            .iter()
            .map(|(rel, hash)| format!(r#""{rel}":"{hash}""#))
            .collect();
        let state = format!(
            r#"{{"packages":{{"a":{{"id":"a",{extra}"enabled":{enabled},"files":{{{}}}}}}}}}"#,
            files.join(",")
        );
        temp.write("ModLibrary/state.json", state.as_bytes());
    }

    fn enabled(temp: &Temp) -> bool {
        let state = read_library_state(&temp.0).unwrap();
        state
            .get("packages")
            .unwrap()
            .get("a")
            .unwrap()
            .get("enabled")
            == Some(&Value::Bool(true))
    }

    #[test]
    fn a_non_ascii_name_is_not_a_package_path() {
        assert!(!is_package_path(
            "mods/\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}.dll"
        ));
        assert!(is_package_path("Native/Packages/x/plugins/a.asi"));
    }

    #[test]
    fn turning_off_keeps_changed_files_and_files_without_a_backup() {
        let (temp, shared) = Temp::new("keep");
        let good = temp.object(b"good");
        let lost = crate::scan::sha256(b"lost");
        temp.write("mods/a.dll", b"good");
        temp.write("mods/b.dll", b"edited");
        temp.write("mods/c.dll", b"lost");
        library(
            &temp,
            "",
            true,
            &[
                ("mods/a.dll", &good),
                ("mods/b.dll", &good),
                ("mods/c.dll", &lost),
            ],
        );
        set_library_package(&shared, "a", false).unwrap();
        assert!(!temp.has("mods/a.dll") && temp.has("mods/b.dll") && temp.has("mods/c.dll"));
        // The changed file is not written over when the package is turned on again.
        assert!(set_library_package(&shared, "a", true).is_err());
        assert!(!temp.has("mods/a.dll") && !enabled(&temp));
    }

    #[test]
    fn deleting_a_switched_off_package_keeps_unowned_files() {
        let (temp, shared) = Temp::new("unowned");
        let hash = temp.object(b"package");
        temp.write("mods/a.dll", b"manual");
        temp.write("mods/disabled/a.dll", b"manual too");
        library(&temp, "", false, &[("mods/a.dll", &hash)]);
        delete_library_package(&shared, "a").unwrap();
        assert!(temp.has("mods/a.dll") && temp.has("mods/disabled/a.dll"));
    }

    #[test]
    fn an_installer_change_without_an_original_is_kept() {
        let (temp, shared) = Temp::new("installer");
        let hash = temp.object(b"new");
        temp.write("mods/a.dll", b"new");
        temp.write("mods/b.dll", b"new");
        temp.write("ModLibrary/installer-backup/1/mods/b.dll", b"old");
        let extra =
            r#""version":"setup.exe","manual":false,"modified":["mods/a.dll","mods/b.dll"],"#;
        library(
            &temp,
            extra,
            true,
            &[("mods/a.dll", &hash), ("mods/b.dll", &hash)],
        );
        set_library_package(&shared, "a", false).unwrap();
        assert!(temp.has("mods/a.dll") && !temp.has("mods/b.dll"));
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_removal_puts_the_package_back() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let (temp, shared) = Temp::new("rollback");
        let hash = temp.object(b"x");
        temp.write("mods/a.dll", b"x");
        temp.write("mods/b.dll", b"x");
        library(
            &temp,
            "",
            true,
            &[("mods/a.dll", &hash), ("mods/b.dll", &hash)],
        );
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(temp.0.join("mods/b.dll"))
            .unwrap();
        assert!(set_library_package(&shared, "a", false).is_err());
        drop(held);
        assert!(temp.has("mods/a.dll") && temp.has("mods/b.dll") && enabled(&temp));
    }

    #[test]
    fn a_damaged_bisect_is_reported() {
        let (temp, shared) = Temp::new("badstate");
        temp.write("ModLibrary/bisect.json", b"{");
        assert!(bisect(&shared, "state", None).is_err());
    }

    #[test]
    fn a_plugin_asi_is_switched_off_into_dot_disabled() {
        let (temp, shared) = Temp::new("dotasi");
        temp.write("plugins/a.asi", b"a");
        toggle(&shared, "plugins/a.asi").unwrap();
        assert!(temp.has("plugins/.disabled/a.asi") && !temp.has("plugins/a.asi"));
        toggle(&shared, "plugins/.disabled/a.asi").unwrap();
        assert!(temp.has("plugins/a.asi"));
        assert_eq!(
            toggled("plugins/b.dll").as_deref(),
            Some("plugins/disabled/b.dll")
        );
    }

    #[test]
    fn delete_mod_removes_identical_twin() {
        let (temp, shared) = Temp::new("delmod");
        temp.write("mods/x.dll", b"same");
        temp.write("native/mods/x.dll", b"same");
        delete_mod(&shared, "mods/x.dll").unwrap();
        assert!(!temp.has("mods/x.dll") && !temp.has("native/mods/x.dll"));
    }

    fn pack(shared: &Shared, paths: &[&str], id: Option<&str>) -> Answer {
        let paths: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
        delete_pack(shared, "Pack", &paths, id)
    }

    fn warned(answer: &Value, text: &str) -> bool {
        answer
            .get("warnings")
            .and_then(Value::as_arr)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .any(|w| w.contains(text))
    }

    #[test]
    fn deleting_a_bundle_takes_its_files_lists_and_empty_folder() {
        let (temp, shared) = Temp::new("pack");
        temp.write("mods/suite/a.dll", b"a");
        temp.write("native/mods/suite/a.dll", b"a");
        temp.write("scripts/disabled/b.lua", b"b");
        temp.write(
            "suite-files.txt",
            b"mods/suite/a.dll\nscripts/b.lua\nsuite-version.txt\n",
        );
        temp.write("suite-version.txt", b"1");
        temp.write(
            "ModLibrary/state.json",
            br#"{"packages":{"m":{"manual":true,"files":{"mods/suite/a.dll":""}}}}"#,
        );
        let answer = pack(
            &shared,
            &["mods/suite/a.dll", "scripts/disabled/b.lua"],
            Some("bundle:suite"),
        )
        .unwrap();
        assert_eq!(answer.get("removed").and_then(Value::as_i64), Some(5));
        assert!(!temp.0.join("mods/suite").exists() && !temp.0.join("native/mods/suite").exists());
        assert!(temp.0.join("mods").is_dir() && temp.0.join("native/mods").is_dir());
        assert!(!temp.has("suite-files.txt") && !temp.has("suite-version.txt"));
        let state = read_library_state(&temp.0).unwrap();
        assert!(state.get("packages").and_then(|p| p.get("m")).is_none());
    }

    #[test]
    fn deleting_a_pack_refuses_protected_and_outside_paths() {
        let (temp, shared) = Temp::new("packbad");
        temp.write("mods/a.dll", b"a");
        temp.write("mods/xinput1_4.dll", b"x");
        temp.write("outside.dll", b"o");
        for bad in [
            "mods/xinput1_4.dll",
            "mods/../outside.dll",
            "outside.dll",
            "C:/mods/a.dll",
            "mods/a.dll:stream",
            "mods\\a.dll",
            "mods/nul.dll",
        ] {
            assert!(pack(&shared, &["mods/a.dll", bad], None).is_err(), "{bad}");
        }
        assert!(
            temp.has("mods/a.dll") && temp.has("mods/xinput1_4.dll") && temp.has("outside.dll")
        );
    }

    #[test]
    fn deleting_a_pack_keeps_managed_files() {
        let (temp, shared) = Temp::new("packowned");
        temp.write("mods/a.dll", b"a");
        temp.write("mods/b.dll", b"b");
        temp.write(
            "ModLibrary/state.json",
            br#"{"packages":{"p":{"manual":false,"files":{"mods/a.dll":""}}}}"#,
        );
        temp.write("suite-manifest.txt", b"mods/a.dll\nmods/b.dll\n");
        let answer = pack(&shared, &["mods/a.dll", "mods/b.dll"], Some("bundle:suite")).unwrap();
        assert!(temp.has("mods/a.dll") && !temp.has("mods/b.dll"));
        assert!(temp.has("suite-manifest.txt"));
        assert!(warned(&answer, "mods/a.dll belongs to"));
    }

    #[test]
    fn deleting_a_pack_keeps_a_differing_twin() {
        let (temp, shared) = Temp::new("packtwin");
        temp.write("mods/a.dll", b"one");
        temp.write("native/mods/a.dll", b"two");
        let answer = pack(&shared, &["mods/a.dll"], None).unwrap();
        assert!(!temp.has("mods/a.dll") && temp.has("native/mods/a.dll"));
        assert!(warned(&answer, "differs"));
    }

    #[test]
    fn given_folder_wins_over_beside_and_saved() {
        let (temp, _) = Temp::new("rootgiven");
        temp.write("given/keep", b"");
        temp.write("install/tequila.exe", b"");
        temp.write("saved/tequila.exe", b"");
        let root = resolve_initial_root(
            Some(temp.0.join("given")),
            Some(&temp.0.join("install/tequila-modtool.exe")),
            Some(temp.0.join("saved")),
        );
        assert_eq!(root, Some(absolute(temp.0.join("given"))));
    }

    #[test]
    fn tools_folder_resolves_to_install_over_saved() {
        let (temp, _) = Temp::new("roottools");
        temp.write("install/tequila.exe", b"");
        temp.write("old/tequila.exe", b"");
        for tools in ["tools", "Tools"] {
            let exe = temp.0.join("install").join(tools).join("tequila-modtool.exe");
            let root = resolve_initial_root(None, Some(&exe), Some(temp.0.join("old")));
            assert_eq!(root, Some(absolute(temp.0.join("install"))));
        }
    }

    #[test]
    fn program_in_install_folder_resolves_to_it() {
        let (temp, _) = Temp::new("rootbeside");
        temp.write("install/tequila.exe", b"");
        temp.write("old/tequila.exe", b"");
        let exe = temp.0.join("install/tequila-modtool.exe");
        let root = resolve_initial_root(None, Some(&exe), Some(temp.0.join("old")));
        assert_eq!(root, Some(absolute(temp.0.join("install"))));
    }

    #[test]
    fn folder_without_the_game_falls_back_to_saved() {
        let (temp, _) = Temp::new("rootrandom");
        temp.write("random/keep", b"");
        temp.write("saved/keep", b"");
        let exe = temp.0.join("random/tequila-modtool.exe");
        let root = resolve_initial_root(None, Some(&exe), Some(temp.0.join("saved")));
        assert_eq!(root, Some(absolute(temp.0.join("saved"))));
    }

    #[test]
    fn only_a_tools_folder_looks_one_level_up() {
        let (temp, _) = Temp::new("rootother");
        temp.write("install/tequila.exe", b"");
        temp.write("saved/keep", b"");
        let exe = temp.0.join("install/other/tequila-modtool.exe");
        let root = resolve_initial_root(None, Some(&exe), Some(temp.0.join("saved")));
        assert_eq!(root, Some(absolute(temp.0.join("saved"))));
    }

    #[test]
    fn the_window_fits_a_small_screen() {
        let (size, smallest) = window_sizes(Some((910.0, 512.0)));
        assert!(size.0 <= 910.0 && size.1 <= 512.0);
        assert!(smallest.0 <= size.0 && smallest.1 <= size.1);
    }
}
