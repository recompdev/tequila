//! The Mods panel's commands. The work is done by `larp-modman`, which the
//! engine and `tequila-mods` use too, on the `mods\` folder beside the chosen
//! tequila.exe. Installing from archives and folders, and the check of each mod
//! file, are in `mods/install.rs` and `mods/pe.rs`.

mod compat;
pub(crate) mod ini;
pub(crate) mod library;
pub(crate) mod install;
pub(crate) mod pe;
mod sync;

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, MutexGuard, TryLockError},
};

use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;

use crate::{Reply, config::Config, process, reply};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModList {
    compatibility: compat::Report,
    library: library::Overview,
    dir: PathBuf,
    all_off: bool,
    /// `LARP_NO_MODS=1` is set, which the game inherits.
    env_off: bool,
    /// The game folder the mods folder is inside of, where nothing is changed.
    game_folder: Option<PathBuf>,
    mods: Vec<ModRow>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModRow {
    name: String,
    path: PathBuf,
    kind: &'static str,
    size: u64,
    enabled: bool,
    position: Option<usize>,
    /// The enabled mod that loads this one in Tequila's place.
    host: Option<String>,
    is_host: bool,
    problem: Option<Problem>,
}

/// Why a mod may not load. The page has the text for each code.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// `broken`, `not64Bit`, `notDll`, `unreadable`, `duplicate` or
    /// `missingDlls`.
    code: &'static str,
    /// The missing DLLs.
    names: Vec<String>,
}

impl Problem {
    fn new(code: &'static str) -> Self {
        Problem {
            code,
            names: Vec::new(),
        }
    }
}

/// What an install did. With `conflicts`, nothing was installed yet: those
/// files are there already and the user has to agree to replace them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallReport {
    list: ModList,
    installed: Vec<String>,
    conflicts: Vec<String>,
    notes: Vec<String>,
}

/// What the Mods page shows: `ModList` without the checks of every mod file.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsOverview {
    library: library::Overview,
    all_off: bool,
    env_off: bool,
    game_folder: Option<PathBuf>,
}

/// What a `manage_library` change did. The page reads the state again itself.
#[derive(Debug, Serialize)]
pub struct ChangeReport {
    installed: Vec<String>,
    conflicts: Vec<String>,
    notes: Vec<String>,
}

/// The mods that load `.asi` files themselves, in lower case: `ASI_HOSTS` of
/// both engines.
const ASI_HOSTS: [&str; 1] = ["vicehook.dll"];

/// Held during a change: an install runs beside the other commands.
static CHANGES: Mutex<()> = Mutex::new(());

/// Waits until no change runs, and keeps others from starting.
pub(crate) fn hold_changes() -> MutexGuard<'static, ()> {
    CHANGES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn mods_dir(config: &Config) -> Result<PathBuf> {
    Ok(process::runtime_dir(&config.paths.larp_exe)?.join("mods"))
}

fn snapshot(dir: PathBuf) -> Result<ModList> {
    let entries = larp_modman::list(&dir).with_context(|| format!("Reading {}", dir.display()))?;
    let host = entries
        .iter()
        .find(|entry| entry.enabled && is_asi_host(&entry.name))
        .map(|entry| entry.name.clone());
    let mut copies: HashMap<String, usize> = HashMap::new();
    for entry in &entries {
        *copies.entry(entry.name.to_lowercase()).or_default() += 1;
    }
    let provided = provided_dlls(&dir, &entries);
    let mods = entries
        .into_iter()
        .map(|entry| ModRow {
            kind: entry.kind.as_str(),
            host: (entry.kind == larp_modman::ModKind::Asi)
                .then(|| host.clone())
                .flatten(),
            is_host: is_asi_host(&entry.name),
            problem: if copies[&entry.name.to_lowercase()] > 1 {
                Some(Problem::new("duplicate"))
            } else {
                problem_of(&entry.path, &provided)
            },
            name: entry.name,
            path: entry.path,
            size: entry.size,
            enabled: entry.enabled,
            position: entry.position,
        })
        .collect();
    let compatibility = compat::scan(&dir);
    let mut library = library::overview(&dir);
    if let Some(root) = dir.parent() {
        library.attribute(root, &compatibility.warnings);
    }
    Ok(ModList {
        compatibility,
        library,
        all_off: larp_modman::is_all_off(&dir),
        env_off: larp_modman::env_off(),
        game_folder: larp_modman::game_folder_of(&dir),
        mods,
        dir,
    })
}

fn page(dir: PathBuf) -> ModsOverview {
    let mut library = library::page_overview(&dir, "vise");
    // Only an installed package can be given a warning.
    if let Some(root) = dir.parent()
        && library.has_package("vise")
    {
        library.attribute(root, &compat::scan(&dir).warnings);
    }
    ModsOverview {
        library,
        all_off: larp_modman::is_all_off(&dir),
        env_off: larp_modman::env_off(),
        game_folder: larp_modman::game_folder_of(&dir),
    }
}

fn is_asi_host(name: &str) -> bool {
    ASI_HOSTS.contains(&name.to_lowercase().as_str())
}

/// Where the DLLs a mod needs may be: the enabled mods, which are loaded under
/// their names, and the folders Windows searches for either engine.
struct Provided {
    mods: HashSet<String>,
    folders: Vec<PathBuf>,
}

impl Provided {
    fn has(&self, dll: &str) -> bool {
        let dll = dll.to_lowercase();
        // Names that Windows maps to its own DLLs; there is no such file.
        dll.starts_with("api-ms-")
            || dll.starts_with("ext-ms-")
            || self.mods.contains(&dll)
            || self
                .folders
                .iter()
                .any(|folder| folder.join(&dll).is_file())
    }
}

fn provided_dlls(dir: &Path, entries: &[larp_modman::ModEntry]) -> Provided {
    let mut folders = Vec::new();
    // `mods` is beside tequila.exe; the native engine is in `native` there.
    if let Some(beside) = dir.parent() {
        folders.extend([beside.to_owned(), beside.join("native")]);
    }
    if let Some(windows) = std::env::var_os("WINDIR").map(PathBuf::from) {
        folders.extend([windows.join("System32"), windows]);
    }
    if let Some(path) = std::env::var_os("PATH") {
        folders.extend(std::env::split_paths(&path).filter(|folder| folder.is_absolute()));
    }
    Provided {
        mods: entries
            .iter()
            .filter(|entry| entry.enabled)
            .map(|entry| entry.name.to_lowercase())
            .collect(),
        folders,
    }
}

fn problem_of(path: &Path, provided: &Provided) -> Option<Problem> {
    let needed = match pe::inspect(path) {
        Err(_) => return Some(Problem::new("unreadable")),
        Ok(Err(fault)) => return Some(Problem::new(fault.code())),
        Ok(Ok(needed)) => needed,
    };
    let names: Vec<String> = needed
        .into_iter()
        .filter(|dll| !provided.has(dll))
        .collect();
    (!names.is_empty()).then_some(Problem {
        code: "missingDlls",
        names,
    })
}

/// Runs one change on the mods folder, never two at once.
fn exclusive<T>(
    config: &Config,
    operation: impl FnOnce(&Path) -> Result<T>,
) -> Result<(T, PathBuf)> {
    let _held = match CHANGES.try_lock() {
        Ok(held) => held,
        Err(TryLockError::Poisoned(held)) => held.into_inner(),
        Err(TryLockError::WouldBlock) => bail!("Another change to the mods is still running"),
    };
    let dir = mods_dir(config)?;
    let done = operation(&dir)?;
    Ok((done, dir))
}

/// Refuses a change while Tequila Mod Tool is bisecting the mods.
fn ensure_no_bisect(dir: &Path) -> Result<()> {
    let root = dir.parent().context("No installation")?;
    ensure!(
        !library::bisect_damaged(root),
        "ModLibrary/bisect.json is damaged or unreadable. Repair or delete it before changing mods here."
    );
    ensure!(
        !library::bisect_active(root),
        "A bisect is running in Tequila Mod Tool. Finish or stop it before changing mods here."
    );
    Ok(())
}

/// Runs one change and returns the folder as it then is.
fn change(config: &Config, operation: impl FnOnce(&Path) -> Result<()>) -> Result<ModList> {
    let ((), dir) = exclusive(config, |dir| {
        ensure_no_bisect(dir)?;
        operation(dir)
    })?;
    snapshot(dir)
}

/// The mods folder, made if it is missing, unless that would write into the
/// game folder.
fn folder_to_open(config: &Config) -> Result<PathBuf> {
    let dir = mods_dir(config)?;
    if !dir.is_dir() {
        ensure!(
            larp_modman::game_folder_of(&dir).is_none(),
            "tequila.exe is inside the game folder, where Tequila never writes"
        );
        fs::create_dir_all(&dir).context("Creating the mods folder")?;
    }
    Ok(dir)
}

#[tauri::command]
pub fn list_mods(config: Config) -> Reply<ModList> {
    reply(mods_dir(&config).and_then(snapshot))
}

/// `list_mods` for the Mods page, off the window's thread.
#[tauri::command]
pub async fn mods_overview(config: Config) -> Reply<ModsOverview> {
    tauri::async_runtime::spawn_blocking(move || reply(mods_dir(&config).map(page)))
        .await
        .unwrap_or_else(|error| Err(error.to_string()))
}

#[tauri::command]
pub fn set_mod_enabled(config: Config, name: String, enabled: bool) -> Reply<ModList> {
    reply(change(&config, |dir| {
        Ok(larp_modman::set_enabled(dir, &name, enabled)?)
    }))
}

/// Installs what was picked or dropped: files, folders and .zip archives.
/// `(async)` runs it beside the window, which stays usable during a long copy.
#[tauri::command(async)]
pub fn install_mods(
    config: Config,
    sources: Vec<PathBuf>,
    overwrite: bool,
) -> Reply<InstallReport> {
    reply((|| {
        let (outcome, dir) = exclusive(&config, |dir| {
            ensure_no_bisect(dir)?;
            install::install(dir, &sources, overwrite)
        })?;
        Ok(InstallReport {
            list: snapshot(dir)?,
            installed: outcome.installed,
            conflicts: outcome.conflicts,
            notes: outcome.notes,
        })
    })())
}

#[tauri::command]
pub fn remove_mod(config: Config, name: String) -> Reply<ModList> {
    reply(change(&config, |dir| install::remove(dir, &name)))
}

#[tauri::command]
pub fn move_mod(config: Config, name: String, position: usize) -> Reply<ModList> {
    reply(change(&config, |dir| {
        Ok(larp_modman::set_position(dir, &name, position)?)
    }))
}

#[tauri::command(async)]
pub fn set_mods_off(config: Config, off: bool) -> Reply<ModList> {
    reply(change(&config, |dir| {
        Ok(larp_modman::set_all_off(dir, off)?)
    }))
}

#[tauri::command]
pub fn open_mods_folder(config: Config) -> Reply<()> {
    reply((|| {
        let dir = folder_to_open(&config)?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(dir)
            .spawn()
            .context("Opening the mods folder")?;
        Ok(())
    })())
}

const MOD_TOOL: &str = "tequila-modtool.exe";

#[derive(Debug, Serialize)]
pub struct ModToolStatus {
    found: bool,
    path: String,
    bisect_active: bool,
    safe_mode: bool,
    /// An earlier change to the library was interrupted and waits for recovery.
    pending: bool,
}

/// The mod tool: in `tools` beside the launcher or tequila.exe, directly beside them, or in `native`.
fn find_mod_tool(root: Option<&Path>) -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_owned));
    let folders = [
        beside.as_ref().map(|dir| dir.join("tools")),
        root.map(|root| root.join("tools")),
        beside,
        root.map(Path::to_owned),
        root.map(|root| root.join("native")),
    ];
    folders
        .into_iter()
        .flatten()
        .map(|folder| folder.join(MOD_TOOL))
        .find(|tool| tool.is_file())
}

#[tauri::command]
pub async fn mod_tool_status(config: Config) -> Reply<ModToolStatus> {
    tauri::async_runtime::spawn_blocking(move || tool_status(&config))
        .await
        .map_err(|error| error.to_string())
}

fn tool_status(config: &Config) -> ModToolStatus {
    let root = process::runtime_dir(&config.paths.larp_exe).ok();
    let tool = find_mod_tool(root.as_deref());
    ModToolStatus {
        found: tool.is_some(),
        path: tool.map(|tool| tool.display().to_string()).unwrap_or_default(),
        bisect_active: root.as_deref().is_some_and(library::bisect_active),
        safe_mode: root.as_deref().is_some_and(library::safe_mode),
        pending: root.is_some_and(|root| root.join("ModLibrary").join("pending.json").is_file()),
    }
}

/// Starts the mod tool on the folder of tequila.exe and does not wait for it.
#[tauri::command]
pub fn open_mod_tool(config: Config) -> Reply<()> {
    reply((|| {
        let root = process::runtime_dir(&config.paths.larp_exe)?;
        let tool = find_mod_tool(Some(&root)).context("tequila-modtool.exe was not found")?;
        process::command(tool)
            .arg("gui")
            .arg(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Starting Tequila Mod Tool")?;
        Ok(())
    })())
}

#[cfg(test)]
pub(crate) mod tests;

#[cfg(test)]
mod mod_tool_tests {
    use super::*;

    #[test]
    fn the_mod_tool_is_looked_for_in_tools_first() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert_eq!(find_mod_tool(Some(root)), None);
        // From the last place searched to the first: each one added wins.
        for folder in [root.join("native"), root.to_owned(), root.join("tools")] {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(MOD_TOOL), b"tool").unwrap();
            assert_eq!(find_mod_tool(Some(root)), Some(folder.join(MOD_TOOL)));
        }
    }

    #[test]
    fn a_damaged_bisect_state_counts_as_a_running_bisect() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        assert!(!library::bisect_active(root));
        let state = root.join("ModLibrary/bisect.json");
        fs::create_dir_all(state.parent().unwrap()).unwrap();
        for (text, active) in [
            ("", true),
            ("{", true),
            ("{}", true),
            (r#"{"active":"no"}"#, true),
            (r#"{"active":true}"#, true),
            (r#"{"active":false}"#, false),
        ] {
            fs::write(&state, text).unwrap();
            assert_eq!(library::bisect_active(root), active, "{text}");
        }
        // There, but not readable as a file.
        fs::remove_file(&state).unwrap();
        fs::create_dir(&state).unwrap();
        assert!(library::bisect_active(root));
    }

    #[test]
    fn safe_off_never_switches_safe_mode_on() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("mods")).unwrap();
        library::action(root, "safe_off", "", "").unwrap();
        assert!(!library::safe_mode(root));
        library::action(root, "safe", "", "").unwrap();
        assert!(library::safe_mode(root));
        for _ in 0..2 {
            library::action(root, "safe_off", "", "").unwrap();
            assert!(!library::safe_mode(root));
        }
    }
}

#[tauri::command]
pub fn set_mod_profile(config: Config, id: String, enabled: bool) -> Reply<ModList> {
    reply(change(&config, |dir| compat::toggle(dir, &id, enabled)))
}

#[tauri::command(async)]
pub fn manage_library(state: tauri::State<'_,crate::Launcher>, config: Config, op:String, id:String, value:String, sources:Vec<PathBuf>, overwrite:bool, replace_owned:Option<bool>)->Reply<ChangeReport>{
 reply((||{
 let _operation=state.operations.try_lock().map_err(|_|anyhow::anyhow!("Another launcher operation is in progress"))?;
 ensure!(!crate::native::leaving(),crate::native::LEAVING);
 ensure!(!state.runner.busy() && !crate::native::running(),"Close the game before changing mods");
 let (out,_)=exclusive(&config,|dir|{
  ensure_no_bisect(dir)?;
  install::check_writable(dir)?;
  let root=dir.parent().context("No installation")?;
  // Discarding is the way out when recovery fails.
  if op!="discard_journal" { library::recover(root)?; }
  if op=="add" { library::add_with_replace(root,&sources,overwrite,None,replace_owned.unwrap_or(false),Some(&config.paths.game_dir)) }
  else { Ok(install::Outcome{notes:library::action(root,&op,&id,&value)?,..Default::default()}) }
 })?;
 Ok(ChangeReport{installed:out.installed,notes:out.notes,conflicts:out.conflicts})
 })())
}

#[tauri::command(async)]
pub fn read_mod_settings(config: Config, id: String) -> Reply<Vec<library::IniFile>> {
    reply(
        exclusive(&config, |dir| {
            library::read_settings(dir.parent().context("No installation")?, &id)
        })
        .map(|(files, _)| files),
    )
}

/// What installing would do, before anything is changed.
#[tauri::command(async)]
pub fn preview_mods(config: Config, sources: Vec<PathBuf>) -> Reply<library::Preview> {
    reply(
        exclusive(&config, |dir| {
            install::check_writable(dir)?;
            library::preview_for(dir.parent().context("No installation")?, &sources, Some(&config.paths.game_dir))
        })
        .map(|(preview, _)| preview),
    )
}
