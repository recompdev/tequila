//! Tequila's mods folder: what is in it, and the few file moves that manage it.
//! The engine, the launcher and `tequila-mods` all go through this crate, so
//! they agree on what is enabled and in what order. It loads nothing: that is
//! the engine's `mods.rs`.
//!
//! Inside `mods\` beside `tequila.exe`:
//!
//! - `*.dll`, `*.asi`: enabled mods.
//! - `disabled\`, `.disabled\`: disabled mods, never loaded. Disabling a mod
//!   moves it to `disabled\`.
//! - `removed\`: removed mods, kept so that a removal can be undone.
//! - `load-order.txt`: optional, one file name per line, first loads first.
//!   Mods it does not list load after the listed ones, by name.
//! - `all-off.txt`: while it exists, no mod is loaded. (Not named `DISABLED`:
//!   Windows ignores case, so that would be the `disabled\` folder.)
//!
//! Only `.dll` and `.asi` files directly in `mods\` and its disabled folders are
//! ever moved, and nothing is deleted except the marker and temporary files.
//! Every change is refused for a `mods\` folder inside the game folder.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

pub mod lcp1;
pub mod manifest;
pub mod proxies;
pub mod truekeys;
pub mod win_errors;

pub const DISABLED_DIR: &str = "disabled";
/// A second name for the disabled folder: read, never created.
pub const DOT_DISABLED_DIR: &str = ".disabled";
pub const REMOVED_DIR: &str = "removed";
pub const ORDER_FILE: &str = "load-order.txt";
pub const OFF_MARKER: &str = "all-off.txt";
/// `LARP_NO_MODS=1` turns mods off for one run, whatever the folder says.
pub const NO_MODS_ENV: &str = "LARP_NO_MODS";

const OFF_TEXT: &str = "All mods are off while this file exists.\r\n\
Delete it, or run mods-all-on.cmd, to turn them back on.\r\n";
const ORDER_HEADER: &str = "# Load order: one mod file name per line, the first loads first.";

/// The game's executable: a folder holding it is the game folder.
pub const GAME_EXE: &str = "game_scarlett_master.exe";

/// Whether a folder called `name` holds disabled mods, in any case.
pub fn is_disabled_dir(name: &str) -> bool {
    same_name(name, DISABLED_DIR) || same_name(name, DOT_DISABLED_DIR)
}

/// The game folder that `dir` is or is inside of, if any.
pub fn game_folder_of(dir: &Path) -> Option<PathBuf> {
    let dir = std::path::absolute(dir).ok()?;
    // A standalone game EXE in a downloads directory must not lock every
    // independent portable installation beneath it. Never exempt the game
    // directory itself or an ancestor containing game archives.
    let mut portable = false;
    for folder in dir.ancestors() {
        if folder.join(GAME_EXE).is_file() {
            if !portable || folder.join("shaders.rpf").is_file() || folder.join("common.rpf").is_file()
                || folder.join("update.rpf").is_file() {
                return Some(folder.to_owned());
            }
        }
        portable |= ["tequila-portable.txt", "tequila-launcher.exe", "tequila.exe"]
            .iter().all(|name| folder.join(name).is_file());
    }
    None
}

/// Refuses a change to a mods folder inside the game folder: by its path, or
/// once links and junctions are followed, for `mods\` and for the disabled
/// and `removed\` folders that files move into or out of. Checked when an operation
/// starts: a link made while it runs is not seen.
fn check_writable(dir: &Path) -> io::Result<()> {
    let [disabled, dot_disabled] = disabled_folders(dir);
    for folder in [dir.to_owned(), disabled, dot_disabled, dir.join(REMOVED_DIR)] {
        let real = resolved(&folder)?;
        if let Some(game) = game_folder_of(&folder).or_else(|| game_folder_of(&real)) {
            return Err(fail(
                ErrorKind::PermissionDenied,
                format!(
                    "{} is inside the game folder ({}), links and junctions followed, \
                     where Tequila never writes; keep tequila.exe and its mods in a \
                     folder of their own",
                    folder.display(),
                    game.display()
                ),
            ));
        }
    }
    Ok(())
}

/// Where `path` really is: the longest part of it that exists, with links and
/// junctions followed, then the rest of it as written.
fn resolved(path: &Path) -> io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut rest = Vec::new();
    let mut existing = path.as_path();
    loop {
        match fs::canonicalize(existing) {
            Ok(real) => return Ok(rest.iter().rev().fold(real, |real, part| real.join(part))),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                match (existing.parent(), existing.file_name()) {
                    (Some(parent), Some(name)) => {
                        rest.push(name.to_owned());
                        existing = parent;
                    }
                    _ => return Ok(path.clone()),
                }
            }
            Err(error) => return Err(error),
        }
    }
}

/// Refuses to write a file through a link or junction, which could lead
/// anywhere, the game folder included.
fn check_not_link(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(fail(
            ErrorKind::PermissionDenied,
            format!(
                "{} is a link or junction; Tequila does not write through links",
                path.display()
            ),
        )),
        _ => Ok(()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Dll,
    Asi,
}

impl ModKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ModKind::Dll => "dll",
            ModKind::Asi => "asi",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModEntry {
    /// The file name, which is also how every operation refers to the mod.
    pub name: String,
    pub path: PathBuf,
    pub kind: ModKind,
    pub size: u64,
    pub enabled: bool,
    /// Load-order position, from 1, among the enabled mods.
    pub position: Option<usize>,
}

pub fn env_off() -> bool {
    std::env::var(NO_MODS_ENV).is_ok_and(|v| v.trim() == "1")
}

/// The kind of mod `path` names, by its extension.
pub fn mod_kind(path: &Path) -> Option<ModKind> {
    let ext = path.extension()?;
    if ext.eq_ignore_ascii_case("dll") {
        Some(ModKind::Dll)
    } else if ext.eq_ignore_ascii_case("asi") {
        Some(ModKind::Asi)
    } else {
        None
    }
}

/// The mod files directly in `folder`, in no particular order; none when the
/// folder does not exist.
pub fn mod_files(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && mod_kind(path).is_some())
        .collect())
}

/// The names listed in the text of a `load-order.txt`: blank lines and lines
/// starting with `#` are skipped, and of a repeated name (in any case) the
/// first counts.
pub fn parse_order(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| seen.insert(line.to_ascii_lowercase()))
        .map(str::to_owned)
        .collect()
}

fn order_text(dir: &Path) -> io::Result<String> {
    match fs::read(dir.join(ORDER_FILE)) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

/// The load order of `dir`; empty when there is no readable `load-order.txt`.
pub fn read_order(dir: &Path) -> Vec<String> {
    order_text(dir)
        .map(|text| parse_order(&text))
        .unwrap_or_default()
}

/// Sorts `files` into load order: those listed in `order` first, as listed,
/// then the rest by path. Listed names with no file are ignored.
pub fn apply_order(order: &[String], files: &mut [PathBuf]) {
    files.sort();
    if order.is_empty() {
        return;
    }
    // Stable, so unlisted files stay sorted by path.
    files.sort_by_key(|path| {
        let name = file_name(path);
        order
            .iter()
            .position(|listed| same_name(listed, &name))
            .unwrap_or(usize::MAX)
    });
}

/// The mods of `dir`: the enabled ones in load order, then the disabled ones.
pub fn list(dir: &Path) -> io::Result<Vec<ModEntry>> {
    let mut enabled = mod_files(dir)?;
    apply_order(&read_order(dir), &mut enabled);
    let mut disabled = Vec::new();
    for folder in disabled_folders(dir) {
        disabled.extend(mod_files(&folder)?);
    }
    disabled.sort_by_key(|path| (file_name(path), path.clone()));
    let entry = |path: PathBuf, position: Option<usize>| {
        mod_kind(&path).map(|kind| ModEntry {
            name: file_name(&path),
            kind,
            size: fs::metadata(&path).map_or(0, |m| m.len()),
            enabled: position.is_some(),
            position,
            path,
        })
    };
    Ok(enabled
        .into_iter()
        .enumerate()
        .filter_map(|(index, path)| entry(path, Some(index + 1)))
        .chain(disabled.into_iter().filter_map(|path| entry(path, None)))
        .collect())
}

/// Moves a mod between `mods\` and its disabled folders, disabling into
/// `mods\disabled\`. Does nothing when it is already where it should be.
pub fn set_enabled(dir: &Path, name: &str, enabled: bool) -> io::Result<()> {
    check_writable(dir)?;
    check_name(name)?;
    let active = find(dir, name)?;
    let mut disabled = find_disabled(dir, name)?;
    if active.is_some() && !disabled.is_empty() {
        return Err(fail(
            ErrorKind::AlreadyExists,
            format!("{name} is both enabled and disabled; remove it, then add the copy you want"),
        ));
    }
    if enabled && disabled.len() > 1 {
        return Err(fail(
            ErrorKind::AlreadyExists,
            format!("{name} is in both disabled folders; remove it, then add the copy you want"),
        ));
    }
    let (source, to) = if enabled {
        (disabled.pop(), dir.to_owned())
    } else {
        (active.clone(), dir.join(DISABLED_DIR))
    };
    match source {
        Some(source) => {
            fs::create_dir_all(&to)?;
            fs::rename(&source, to.join(file_name(&source)))
        }
        None if enabled && active.is_some() => Ok(()),
        None if !enabled && !disabled.is_empty() => Ok(()),
        None => Err(not_found(name)),
    }
}

/// Copies the `.dll` or `.asi` file `source` into `mods\`, enabled. A mod of
/// the same name, enabled or disabled, is only replaced when `overwrite` is
/// set (else [`ErrorKind::AlreadyExists`]), and then moves to `removed\`.
pub fn add(dir: &Path, source: &Path, overwrite: bool) -> io::Result<PathBuf> {
    check_writable(dir)?;
    let name = source.file_name().and_then(OsStr::to_str).ok_or_else(|| {
        fail(
            ErrorKind::InvalidInput,
            format!("{} is not a mod file", source.display()),
        )
    })?;
    check_name(name)?;
    if !source.is_file() {
        return Err(fail(
            ErrorKind::NotFound,
            format!("{} is not a file", source.display()),
        ));
    }
    let mut existing: Vec<PathBuf> = find(dir, name)?.into_iter().collect();
    existing.extend(find_disabled(dir, name)?);
    if existing
        .iter()
        .any(|installed| same_file(installed, source))
    {
        return Err(fail(
            ErrorKind::InvalidInput,
            format!("{name} is that file already; use enable or disable"),
        ));
    }
    if !existing.is_empty() && !overwrite {
        return Err(fail(
            ErrorKind::AlreadyExists,
            format!("{name} is already installed"),
        ));
    }
    fs::create_dir_all(dir)?;
    // Copy first, under a name that is not loaded, so that a failed copy
    // leaves the installed mod as it was.
    let part = dir.join(format!("{name}.part"));
    let target = dir.join(name);
    check_not_link(&part)?;
    let copied = fs::copy(source, &part)
        .and_then(|_| {
            existing
                .iter()
                .try_for_each(|old| move_to_removed(dir, old))
        })
        .and_then(|()| fs::rename(&part, &target));
    if let Err(error) = copied {
        let _ = fs::remove_file(&part);
        return Err(error);
    }
    Ok(target)
}

/// Removes a mod by moving it (every copy, should there be several) to
/// `removed\`.
pub fn remove(dir: &Path, name: &str) -> io::Result<()> {
    check_writable(dir)?;
    check_name(name)?;
    let mut found: Vec<PathBuf> = find(dir, name)?.into_iter().collect();
    found.extend(find_disabled(dir, name)?);
    if found.is_empty() {
        return Err(not_found(name));
    }
    found.iter().try_for_each(|path| move_to_removed(dir, path))
}

/// Puts an enabled mod at `position` (from 1; past the end means last) and
/// writes `load-order.txt`. Comment lines move to the top; names it listed for
/// mods that are not enabled now keep their place after the name before them.
pub fn set_position(dir: &Path, name: &str, position: usize) -> io::Result<()> {
    check_writable(dir)?;
    check_name(name)?;
    if position == 0 {
        return Err(fail(ErrorKind::InvalidInput, "positions start at 1".into()));
    }
    let text = order_text(dir)?;
    let old_order = parse_order(&text);
    let mut files = mod_files(dir)?;
    apply_order(&old_order, &mut files);
    let mut names: Vec<String> = files.iter().map(|path| file_name(path)).collect();
    let from = names
        .iter()
        .position(|n| same_name(n, name))
        .ok_or_else(|| fail(ErrorKind::NotFound, format!("{name} is not an enabled mod")))?;
    let moved = names.remove(from);
    if moved.starts_with('#') || moved != moved.trim() {
        return Err(fail(
            ErrorKind::InvalidInput,
            format!("{moved}: a name starting with # or a space cannot be listed; rename it"),
        ));
    }
    names.insert((position - 1).min(names.len()), moved);

    let mut previous: Option<usize> = None;
    for old in old_order {
        match names.iter().position(|n| same_name(n, &old)) {
            Some(index) => previous = Some(index),
            None => {
                let index = previous.map_or(0, |i| i + 1);
                names.insert(index, old);
                previous = Some(index);
            }
        }
    }

    let mut lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('#'))
        .collect();
    if lines.is_empty() {
        lines.push(ORDER_HEADER);
    }
    lines.extend(names.iter().map(String::as_str));
    let part = dir.join(format!("{ORDER_FILE}.part"));
    check_not_link(&part)?;
    fs::write(&part, lines.join("\r\n") + "\r\n")?;
    fs::rename(&part, dir.join(ORDER_FILE))
}

/// Turns all mods off or back on, with the marker file.
pub fn set_all_off(dir: &Path, off: bool) -> io::Result<()> {
    check_writable(dir)?;
    let marker = dir.join(OFF_MARKER);
    if off {
        fs::create_dir_all(dir)?;
        check_not_link(&marker)?;
        fs::write(marker, OFF_TEXT)
    } else {
        match fs::remove_file(marker) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

pub fn is_all_off(dir: &Path) -> bool {
    dir.join(OFF_MARKER).exists()
}

fn fail(kind: ErrorKind, message: String) -> io::Error {
    io::Error::new(kind, message)
}

fn not_found(name: &str) -> io::Error {
    fail(ErrorKind::NotFound, format!("there is no mod named {name}"))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Every operation takes a bare `.dll` or `.asi` file name, so that none can
/// reach outside the mods folder, and not one Windows takes for a device.
fn check_name(name: &str) -> io::Result<()> {
    let path = Path::new(name);
    let bare = !name.contains(['/', '\\', ':']) && path.file_name() == Some(OsStr::new(name));
    if bare && mod_kind(path).is_some() && !windows_reserved(name) {
        Ok(())
    } else {
        Err(fail(
            ErrorKind::InvalidInput,
            format!("{name} is not a mod file name (a .dll or .asi file, without folders)"),
        ))
    }
}

/// A name Windows does not treat as an ordinary file name: a device (`CON`,
/// `NUL`, `COM1`, `LPT²` and so on, in any case, whatever follows the first
/// dot) or one ending in a dot or a space.
fn windows_reserved(name: &str) -> bool {
    if name.ends_with(['.', ' ']) {
        return true;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|digit| {
            let mut chars = digit.chars();
            matches!(
                (chars.next(), chars.next()),
                (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
            )
        })
    };
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || numbered("COM")
        || numbered("LPT")
}

/// The mod file of `folder` called `name`, in any case.
fn find(folder: &Path, name: &str) -> io::Result<Option<PathBuf>> {
    Ok(mod_files(folder)?
        .into_iter()
        .find(|path| same_name(&file_name(path), name)))
}

fn disabled_folders(dir: &Path) -> [PathBuf; 2] {
    [dir.join(DISABLED_DIR), dir.join(DOT_DISABLED_DIR)]
}

/// The disabled copies of the mod called `name`, one per disabled folder.
fn find_disabled(dir: &Path, name: &str) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for folder in disabled_folders(dir) {
        found.extend(find(&folder, name)?);
    }
    Ok(found)
}

fn same_file(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Moves `file` into `removed\`, numbering it rather than replacing an earlier
/// removal.
fn move_to_removed(dir: &Path, file: &Path) -> io::Result<()> {
    let removed = dir.join(REMOVED_DIR);
    fs::create_dir_all(&removed)?;
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let ext = file.extension().unwrap_or_default().to_string_lossy();
    let mut target = removed.join(file_name(file));
    let mut number = 2;
    while target.symlink_metadata().is_ok() {
        target = removed.join(format!("{stem} ({number}).{ext}"));
        number += 1;
    }
    fs::rename(file, target)
}

#[cfg(test)]
mod tests;

pub mod compat;
pub mod catalog;
