//! Sharing game saves through the F1 menu (EXPORT SAVE, IMPORT SAVE). From Darner's `save_share.rs` (GPL-3.0-or-later).
//!
//! A save is the title's data folder's `saves` (the game's save containers)
//! and `storage` (its persistent local storage), under `<data>\<title id>`.
//! Export writes them into one zip file in `Saves` beside the game's
//! executable, to send as it is; another player puts that zip into their own
//! `Saves` and picks it in the menu's list. An import is staged
//! (`import-pending` in the data folder) and put in place at the next start,
//! before the title runs: the running game holds its saves and would write
//! over an import with its next autosave. The save it replaces is zipped into
//! `Saves` first ("backup before import ..."), so nothing is lost.
//!
//! Where a host launcher named a folder for everything written (`larp_core::user_dir`), its
//! `save-exports` takes the place of `Saves` here and below.
//!
//! A zip zipped again by hand (Windows' "Compress to ZIP file", with the
//! export's folder around it) imports too, and so does a save folder put in
//! `Saves` as it is (as the first test build exported them).

use super::zip;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The folders of `<data>\<title id>` that make a save.
pub const PARTS: [&str; 2] = ["saves", "storage"];
/// An import must have this part.
const NEEDED: &str = "saves";
/// Where an import waits for the next start, in `<data>\<title id>`.
const PENDING: &str = "import-pending";
/// Backups go here when the game folder cannot be written.
const BACKUPS: &str = "save-backups";
/// The game keeps its own settings (picture, controls, sound) in a save container of this name
/// (`SettingsProfileSettings~<id>`): never exported nor imported, and the player's own is kept
/// when an import replaces the save (an import overwrote the player's settings, 2026-11-28).
const SETTINGS: &str = "SettingsProfileSettings";

fn is_settings(name: &str) -> bool {
    name.starts_with(SETTINGS)
}

/// Inside `saves`: the folder of the one player (`{:016X}` of our XUID), then the
/// title's (`<scid>`), then the save containers (`<name>~<16 hex digits>`). Zips shared by
/// hand often start at one of these instead of at `saves` (one did, 2026-11-28).
const USER: &str = "0009000000000001";
const SCID: &str = "00000000-0000-0000-0000-00007952987a";

fn is_container(name: &str) -> bool {
    name.split_once('~').is_some_and(|(kind, id)| {
        !kind.is_empty() && id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// Where a zip that starts inside `saves` puts the entry `parts`, if it does.
fn inside_saves(parts: &[&str]) -> Option<PathBuf> {
    let found = |is: &dyn Fn(&str) -> bool| parts.iter().take(3).position(|p| is(p));
    let mut to = PathBuf::from(NEEDED);
    let at = if let Some(at) = found(&|p| p.eq_ignore_ascii_case(USER)) {
        at
    } else if let Some(at) = found(&|p| p.eq_ignore_ascii_case(SCID)) {
        to.push(USER);
        at
    } else {
        let at = found(&is_container)?;
        to.push(USER);
        to.push(SCID);
        at
    };
    Some(to.join(parts[at..].iter().collect::<PathBuf>()))
}

/// The folders [`start`] found: `<data>\<title id>` and `Saves` in the game's folder.
static FOLDERS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

/// `<data>\<title id>` (a profile's folder in it): where the running title's saves are (set by [`start`]).
pub fn data() -> Option<PathBuf> {
    FOLDERS.get().map(|f| f.0.clone())
}

/// `save-exports` in the folder a host launcher named, if it did: there instead of in `Saves`.
pub(crate) fn elsewhere() -> Option<PathBuf> {
    larp_core::user_dir::folder("save-exports")
}

fn share_folder(elsewhere: Option<PathBuf>, game: &Path) -> PathBuf {
    elsewhere.unwrap_or_else(|| game.join("Saves"))
}

/// `Saves` beside the game's executable, or [`elsewhere`] (set by [`start`]).
pub fn share() -> Option<PathBuf> {
    FOLDERS.get().map(|f| f.1.clone())
}

/// A folder of our own for work in progress, deleted when dropped unless kept
/// ([`Scratch::keep`]).
struct Scratch(Option<PathBuf>);

impl Scratch {
    /// A new folder `<prefix><pid>-<n>` in `dir`.
    fn new_in(dir: &Path, prefix: &str) -> io::Result<Scratch> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = dir.join(format!("{prefix}{}-{n}", std::process::id()));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Scratch(Some(path))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn path(&self) -> &Path {
        self.0.as_deref().expect("a scratch folder not kept yet")
    }

    /// The folder, left in place.
    fn keep(mut self) -> PathBuf {
        self.0.take().expect("a scratch folder not kept yet")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

pub(crate) fn now() -> windows_sys::Win32::Foundation::SYSTEMTIME {
    // SAFETY: plain numbers.
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    // SAFETY: fills a plain structure of ours.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    t
}

/// The local time as a file name can hold it: `2026-11-27 23-45-10`.
pub fn stamp() -> String {
    let t = now();
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn bad(text: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text.into())
}

/// `(time, date)` now, as a zip holds them.
pub(crate) fn dos_now() -> (u16, u16) {
    let t = now();
    let time = (t.wHour << 11) | (t.wMinute << 5) | (t.wSecond / 2);
    let date = (t.wYear.saturating_sub(1980) << 9) | (t.wMonth << 5) | t.wDay;
    (time, date)
}

/// Every folder and file in `dir`, named `prefix/...` with `/` between parts.
fn gather(dir: &Path, prefix: &str, out: &mut Vec<zip::Entry>) -> io::Result<()> {
    out.push((format!("{prefix}/"), Vec::new()));
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() && is_settings(&entry.file_name().to_string_lossy()) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            gather(&entry.path(), &name, out)?;
        } else {
            out.push((name, std::fs::read(entry.path())?));
        }
    }
    Ok(())
}

/// Where an entry of a zip goes in `<data>\<title id>`: `saves/...` or
/// `storage/...`, with at most one folder around them. `None`: not part of
/// a save (a readme, say). A name that could reach out of the folder is refused.
fn place(name: &str) -> io::Result<Option<PathBuf>> {
    let parts: Vec<&str> = name.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    for p in &parts {
        if *p == ".." || p.chars().any(|c| c.is_control() || r#"<>:"|?*"#.contains(c)) || p.ends_with([' ', '.']) {
            return Err(bad(format!("{name}: not a name a save has")));
        }
    }
    // (The game's settings, in zips made before they were left out: the player keeps theirs.)
    if parts.iter().any(|p| is_settings(p)) {
        return Ok(None);
    }
    // The part as [`PARTS`] names it: a zip's `Saves` was found here, but [`unzip`] looks
    // for the import's `saves` by its exact name and refused it ("no save in that zip").
    let part = parts.iter().take(2).enumerate().find_map(|(at, p)| PARTS.iter().find(|k| p.eq_ignore_ascii_case(k)).map(|k| (at, *k)));
    match part {
        Some((at, part)) => Ok(Some(std::iter::once(part).chain(parts[at + 1..].iter().copied()).collect::<PathBuf>())),
        None => Ok(inside_saves(&parts)),
    }
}

/// Writes the save in `data` into a new zip `<name>.zip` in `share`. The zip.
pub fn export(data: &Path, share: &Path, name: &str) -> io::Result<PathBuf> {
    if !data.join(NEEDED).is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no save yet"));
    }
    let to = share.join(format!("{name}.zip"));
    if to.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} exists", to.display())));
    }
    let mut entries = Vec::new();
    for part in PARTS {
        let from = data.join(part);
        if from.is_dir() {
            gather(&from, part, &mut entries)?;
        }
    }
    let bytes = zip::write(&entries, dos_now())?;
    std::fs::create_dir_all(share)?;
    // Written whole under another name first: a zip is never seen half written.
    let part = share.join(format!("{name}.zip.part"));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, &to).inspect_err(|_| drop(std::fs::remove_file(&part)))?;
    Ok(to)
}

/// What `share` holds to import, newest first: its zip files, and save
/// folders (with a `saves` folder) put there as they are.
pub fn exports(share: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(share) else { return Vec::new() };
    let mut found: Vec<(std::time::SystemTime, String)> = entries
        .flatten()
        .filter(|e| {
            let path = e.path();
            if path.is_dir() {
                path.join(NEEDED).is_dir()
            } else {
                path.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip"))
            }
        })
        .filter_map(|e| {
            let when = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            Some((when, e.file_name().into_string().ok()?))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, name)| name).collect()
}

/// Copies the folder `from` into `to` (made), with everything in it (`settings`: also the
/// game's settings containers).
fn copy_dir(from: &Path, to: &Path, settings: bool) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            if !settings && is_settings(&entry.file_name().to_string_lossy()) {
                continue;
            }
            copy_dir(&entry.path(), &target, settings)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Unpacks the save in the zip `bytes` into `to`. Nothing is written unless the whole zip reads.
fn unzip(bytes: &[u8], to: &Path) -> io::Result<()> {
    let mut placed = Vec::new();
    for (name, data) in zip::read(bytes)? {
        if let Some(at) = place(&name)? {
            let folder = name.ends_with('/');
            if !folder && at.components().count() == 1 {
                return Err(bad(format!("{name}: expected a save directory")));
            }
            placed.push((folder, at, data));
        }
    }
    if !placed.iter().any(|(_, at, _)| at.starts_with(NEEDED)) {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no save in that zip (no saves folder)"));
    }
    for (folder, at, data) in placed {
        let path = to.join(at);
        if folder {
            std::fs::create_dir_all(&path)?;
        } else {
            if let Some(up) = path.parent() {
                std::fs::create_dir_all(up)?;
            }
            std::fs::write(&path, data)?;
        }
    }
    Ok(())
}

/// Stages the save `name` of `share` (a zip, or a save folder) to be put in
/// place at the next start ([`start`]).
pub fn stage(data: &Path, share: &Path, name: &str) -> io::Result<()> {
    let from = share.join(name);
    let is_zip = from.is_file();
    if !is_zip && !from.join(NEEDED).is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} has no save", from.display())));
    }

    // Prepare the replacement alongside the pending import so promotion can use a rename.
    std::fs::create_dir_all(data)?;
    let scratch = Scratch::new_in(data, "import-staging-")?;
    let replacement = scratch.path().join("replacement");
    if is_zip {
        unzip(&std::fs::read(&from)?, &replacement)?;
    } else {
        for part in PARTS {
            let source = from.join(part);
            if part == NEEDED || source.is_dir() {
                copy_dir(&source, &replacement.join(part), false)?;
            }
        }
    }

    let pending = data.join(PENDING);
    let previous = scratch.path().join("previous");
    let had_previous = match std::fs::rename(&pending, &previous) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    if let Err(error) = std::fs::rename(&replacement, &pending) {
        if had_previous && let Err(restore_error) = std::fs::rename(&previous, &pending) {
            let preserved = scratch.keep().join("previous");
            return Err(io::Error::new(
                error.kind(),
                format!(
                    "could not stage replacement ({error}). Could not restore the previous import ({restore_error}). It is kept at {}",
                    preserved.display(),
                ),
            ));
        }
        return Err(error);
    }
    Ok(())
}

/// Copies the game's settings containers in `old` (the save being replaced) to the same places
/// in `new` (the import, which has none), so the player's settings outlast the import.
fn keep_settings(old: &Path, new: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(old)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let target = new.join(entry.file_name());
        if is_settings(&entry.file_name().to_string_lossy()) {
            if !target.exists() {
                copy_dir(&entry.path(), &target, true)?;
            }
        } else {
            keep_settings(&entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Whether an import waits for the next start.
pub fn staged(data: &Path) -> bool {
    data.join(PENDING).join(NEEDED).is_dir()
}

/// Puts a staged import in place: the save there now is zipped first (into
/// `share`, else `<data>\save-backups`), then each part of the import takes
/// the place of the one it replaces (a part the import lacks is kept). The
/// backup, or `None` when nothing was staged.
pub fn apply(data: &Path, share: &Path, stamp: &str) -> io::Result<Option<PathBuf>> {
    let pending = data.join(PENDING);
    if !staged(data) {
        return Ok(None);
    }

    let parts: Vec<_> = PARTS
        .into_iter()
        .filter(|&part| part == NEEDED || pending.join(part).is_dir())
        .collect();
    let work = Scratch::new_in(data, "import-apply-")?;
    let prepared = work.path().join("prepared");
    let previous = work.path().join("previous");
    std::fs::create_dir(&previous)?;
    let mut originals = Vec::with_capacity(parts.len());
    for &part in &parts {
        let old = data.join(part);
        let next = prepared.join(part);
        copy_dir(&pending.join(part), &next, false)?;
        match std::fs::metadata(&old) {
            Ok(metadata) if metadata.is_dir() => {
                keep_settings(&old, &next)?;
                originals.push(part);
            }
            Ok(_) => return Err(bad(format!("{}: expected a save directory", old.display()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }

    let name = format!("backup before import {stamp}");
    let backup = if data.join(NEEDED).is_dir() {
        match export(data, share, &name) {
            Ok(to) => Some(to),
            // (A game folder that cannot be written, such as one under Program Files.)
            Err(_) => Some(export(data, &data.join(BACKUPS), &name)?),
        }
    } else {
        None
    };

    // Retain the original directories and the queued import until every
    // replacement is in place. Reverse only the renames that succeeded.
    let mut moves = Vec::with_capacity(2 * parts.len() + 1);
    let mut move_path = |from: PathBuf, to: PathBuf| -> io::Result<()> {
        std::fs::rename(&from, &to)?;
        moves.push((from, to));
        Ok(())
    };
    let applied = (|| {
        for part in originals {
            move_path(data.join(part), previous.join(part))?;
        }
        for part in parts {
            move_path(prepared.join(part), data.join(part))?;
        }
        move_path(pending, work.path().join("queued"))
    })();
    if let Err(error) = applied {
        let mut restore_error = None;
        for (from, to) in moves.into_iter().rev() {
            if let Err(error) = std::fs::rename(to, from) {
                let _ = restore_error.get_or_insert(error);
            }
        }
        if let Some(restore_error) = restore_error {
            let recovery = work.keep();
            return Err(io::Error::new(
                error.kind(),
                format!(
                    "could not apply the import ({error}). Could not restore a directory ({restore_error}). Recovery files are at {}",
                    recovery.display(),
                ),
            ));
        }
        return Err(error);
    }
    Ok(Some(backup.unwrap_or_else(|| data.join(PARTS[0]))))
}

/// At start, before the title runs: the folders the menu uses (`data`,
/// `<data>\<title id>`; `Saves` in `game`, the executable's folder, or [`elsewhere`]), and a
/// staged import put in place. A line for the console, if one was.
pub fn start(data: &Path, game: &Path) -> Option<String> {
    let share = share_folder(elsewhere(), game);
    let _ = FOLDERS.set((data.to_path_buf(), share.clone()));
    match apply(data, &share, &stamp()) {
        Ok(None) => None,
        Ok(Some(backup)) => {
            tracing::info!(backup = %backup.display(), "save import: put in place; the save it replaced was zipped first");
            Some(format!("save imported (the save it replaced was zipped to {})", backup.display()))
        }
        Err(e) => {
            tracing::warn!(error = %e, "save import could not be applied");
            Some(format!("the save import failed ({e})"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("larp-save-share-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn the_zips_are_elsewhere_only_if_a_host_launcher_wants_that() {
        assert_eq!(share_folder(Some("own".into()), Path::new("game")), PathBuf::from("own"));
        assert_eq!(share_folder(None, Path::new("game")), Path::new("game").join("Saves"));
    }

    const SLOT: &str = "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/Player~333dc56ddffd8ea0/v34/0";

    #[test]
    fn a_failed_import_keeps_the_pending_save() {
        let data = Scratch::new_in(&std::env::temp_dir(), "larp-save-share-t").unwrap();
        let share = Scratch::new_in(&std::env::temp_dir(), "larp-save-share-t").unwrap();
        put(&share.path().join("first").join(SLOT), "first progress");
        put(&share.path().join("first/storage/cache"), "first storage");
        put(&share.path().join("second").join(SLOT), "second progress");
        let entries = [
            (SLOT.to_owned(), b"partial progress".to_vec()),
            (format!("{SLOT}/child"), b"cannot be extracted".to_vec()),
        ];
        let bytes = zip::write(&entries, (0, 0)).unwrap();
        std::fs::write(share.path().join("damaged.zip"), bytes).unwrap();

        stage(data.path(), share.path(), "first").unwrap();
        assert!(stage(data.path(), share.path(), "damaged.zip").is_err());
        assert!(staged(data.path()));
        let pending = data.path().join(PENDING);
        assert_eq!(read(&pending.join(SLOT)), "first progress");
        assert_eq!(read(&pending.join("storage/cache")), "first storage");

        stage(data.path(), share.path(), "second").unwrap();
        apply(data.path(), share.path(), "retry").unwrap().unwrap();
        assert_eq!(read(&data.path().join(SLOT)), "second progress");
        assert!(!data.path().join("storage/cache").exists());
    }

    #[test]
    fn a_file_named_saves_is_not_a_save_folder() {
        let data = Scratch::new_in(&std::env::temp_dir(), "larp-save-share-t").unwrap();
        let share = Scratch::new_in(&std::env::temp_dir(), "larp-save-share-t").unwrap();
        let entries = [("saves".to_owned(), b"not a folder".to_vec())];
        let bytes = zip::write(&entries, (0, 0)).unwrap();
        std::fs::write(share.path().join("invalid.zip"), bytes).unwrap();

        let error = stage(data.path(), share.path(), "invalid.zip").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(!data.path().join(PENDING).exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_storage_directory_leaves_the_live_and_queued_saves_intact() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };

        let data = Scratch::new_in(&std::env::temp_dir(), "larp-save-share-t").unwrap();
        let share = Scratch::new_in(&std::env::temp_dir(), "larp-save-share-t").unwrap();
        let settings = format!("saves/{USER}/{SCID}/{SETTINGS}~0123456789abcdef/v1/0");
        let live_storage = data.path().join("storage/cache");
        put(&data.path().join(SLOT), "current progress");
        put(&data.path().join(&settings), "current settings");
        put(&live_storage, "current storage");
        put(&share.path().join("replacement").join(SLOT), "replacement progress");
        put(&share.path().join("replacement/storage/cache"), "replacement storage");
        stage(data.path(), share.path(), "replacement").unwrap();

        let held = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(data.path().join("storage"))
            .unwrap();
        assert!(apply(data.path(), share.path(), "locked").is_err());
        assert_eq!(read(&data.path().join(SLOT)), "current progress");
        assert_eq!(read(&data.path().join(&settings)), "current settings");
        assert_eq!(read(&live_storage), "current storage");
        assert!(staged(data.path()));
        drop(held);

        put(&data.path().join(&settings), "updated settings");
        apply(data.path(), share.path(), "unlocked").unwrap().unwrap();
        assert_eq!(read(&data.path().join(SLOT)), "replacement progress");
        assert_eq!(read(&data.path().join(&settings)), "updated settings");
        assert_eq!(read(&live_storage), "replacement storage");
        assert!(!staged(data.path()));
    }

    #[test]
    fn an_exported_zip_imports_on_another_pc_and_the_old_save_is_kept() {
        let (mine, theirs, share, third) = (folder("mine"), folder("theirs"), folder("share"), folder("third"));
        let big = "progress ".repeat(10_000); // packs small: deflated
        put(&mine.join(SLOT), &big);
        put(&mine.join("storage/settings/a"), "my storage");
        std::fs::create_dir_all(mine.join("saves/empty folder")).unwrap();
        put(&theirs.join(SLOT), "their progress");
        // Export: one zip, the save left as it was.
        let out = export(&mine, &share, "save 1").unwrap();
        assert_eq!(out, share.join("save 1.zip"));
        assert!(std::fs::metadata(&out).unwrap().len() < 10_000, "deflated");
        assert_eq!(read(&mine.join(SLOT)), big);
        assert!(export(&mine, &share, "save 1").is_err(), "an export never writes over another");
        assert_eq!(exports(&share), ["save 1.zip"]);
        // Import on the other PC: staged, put in place at the next start.
        stage(&theirs, &share, "save 1.zip").unwrap();
        assert!(staged(&theirs));
        assert_eq!(read(&theirs.join(SLOT)), "their progress", "nothing changes while the game runs");
        let backup = apply(&theirs, &share, "t1").unwrap().unwrap();
        assert_eq!(read(&theirs.join(SLOT)), big);
        assert_eq!(read(&theirs.join("storage/settings/a")), "my storage");
        assert!(theirs.join("saves/empty folder").is_dir());
        assert!(!staged(&theirs));
        assert_eq!(apply(&theirs, &share, "t2").unwrap(), None, "applied once");
        // The backup is a zip of the save it replaced.
        assert_eq!(backup, share.join("backup before import t1.zip"));
        stage(&third, &share, "backup before import t1.zip").unwrap();
        apply(&third, &share, "t3").unwrap();
        assert_eq!(read(&third.join(SLOT)), "their progress");
        for f in [mine, theirs, share, third] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    #[test]
    fn a_zip_zipped_again_by_hand_imports_and_one_reaching_out_is_refused() {
        let (data, share) = (folder("byhand"), folder("share-byhand"));
        let t = (0, 0);
        // As Windows' "Compress to ZIP file" makes it: the export's folder around it.
        let wrapped = zip::write(
            &[
                ("save 1/".to_owned(), Vec::new()),
                (format!("save 1\\{}", SLOT.replace('/', "\\")), b"progress".to_vec()),
                ("save 1/readme.txt".to_owned(), b"hi".to_vec()),
            ],
            t,
        )
        .unwrap();
        std::fs::write(share.join("wrapped.zip"), wrapped).unwrap();
        stage(&data, &share, "wrapped.zip").unwrap();
        apply(&data, &share, "t").unwrap();
        assert_eq!(read(&data.join(SLOT)), "progress");
        assert!(!data.join("readme.txt").exists());
        // Names that would land outside the save are refused, and nothing is staged.
        for name in ["saves/../../evil.dll", "saves/C:/evil", "../saves/x"] {
            let zipped = zip::write(&[("saves/ok".to_owned(), b"1".to_vec()), (name.to_owned(), b"x".to_vec())], t).unwrap();
            std::fs::write(share.join("evil.zip"), zipped).unwrap();
            assert!(stage(&data, &share, "evil.zip").is_err(), "{name}");
            assert!(!staged(&data), "{name}");
        }
        // A damaged zip, and one with no save in it.
        let mut damaged = zip::write(&[("saves/a".to_owned(), b"some bytes here".to_vec())], t).unwrap();
        damaged[30 + "saves/a".len() + 2] ^= 0xff; // in the file's bytes, after its local header
        std::fs::write(share.join("damaged.zip"), damaged).unwrap();
        assert!(stage(&data, &share, "damaged.zip").is_err());
        std::fs::write(share.join("other.zip"), zip::write(&[("photo.png".to_owned(), vec![1])], t).unwrap()).unwrap();
        assert_eq!(stage(&data, &share, "other.zip").unwrap_err().kind(), io::ErrorKind::NotFound);
        std::fs::write(share.join("not a zip.zip"), b"hello").unwrap();
        assert!(stage(&data, &share, "not a zip.zip").is_err());
        assert!(!staged(&data));
        for f in [data, share] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    /// A zip whose parts are named in other letters (`Saves`, `STORAGE`, as a player may
    /// name the folders they zip) imports, into the parts as the game names them.
    #[test]
    fn a_zip_with_its_parts_named_in_capitals_imports() {
        let (data, share) = (folder("capitals"), folder("share-capitals"));
        let slot = SLOT.strip_prefix("saves/").unwrap();
        let zipped = zip::write(
            &[
                (format!("my save/Saves/{slot}"), b"progress".to_vec()),
                ("my save/STORAGE/settings/a".to_owned(), b"storage".to_vec()),
            ],
            (0, 0),
        )
        .unwrap();
        std::fs::write(share.join("capitals.zip"), zipped).unwrap();
        stage(&data, &share, "capitals.zip").unwrap();
        assert!(staged(&data));
        apply(&data, &share, "t").unwrap();
        assert_eq!(read(&data.join(SLOT)), "progress");
        assert_eq!(read(&data.join("storage/settings/a")), "storage");
        let names: Vec<String> = std::fs::read_dir(&data).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.contains(&"saves".to_owned()) && names.contains(&"storage".to_owned()), "{names:?}");
        assert_eq!(place("Saves/a").unwrap(), Some(PathBuf::from("saves/a")));
        for f in [data, share] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    #[test]
    fn a_zip_of_what_is_inside_the_saves_folder_imports() {
        let (data, share) = (folder("inside"), folder("share-inside"));
        let t = (0, 0);
        let slot = SLOT.strip_prefix("saves/").unwrap();
        let from_scid = slot.strip_prefix("0009000000000001/").unwrap();
        let from_container = from_scid.strip_prefix("00000000-0000-0000-0000-00007952987a/").unwrap();
        // Zipped from the player's folder (as one shared save was), from the title's, from the
        // containers themselves, and inside another folder of the zip's own.
        for (n, name) in [slot.to_owned(), from_scid.to_owned(), from_container.to_owned(), format!("mine/{slot}")].iter().enumerate() {
            let text = format!("progress {n}");
            let mut dirs: Vec<(String, Vec<u8>)> = Vec::new();
            let mut at = 0;
            while let Some(i) = name[at..].find('/') {
                at += i + 1;
                dirs.push((name[..at].to_owned(), Vec::new()));
            }
            dirs.push((name.clone(), text.clone().into_bytes()));
            dirs.push(("readme.txt".to_owned(), b"hi".to_vec()));
            std::fs::write(share.join("inside.zip"), zip::write(&dirs, t).unwrap()).unwrap();
            stage(&data, &share, "inside.zip").unwrap();
            apply(&data, &share, &format!("t{n}")).unwrap();
            assert_eq!(read(&data.join(SLOT)), text, "{name}");
            assert!(!data.join("readme.txt").exists() && !data.join("saves").join("readme.txt").exists());
        }
        for f in [data, share] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    #[test]
    fn the_game_settings_are_never_shared_and_the_players_own_are_kept() {
        let (mine, theirs, share) = (folder("set-mine"), folder("set-theirs"), folder("set-share"));
        let user = "saves/0009000000000001/00000000-0000-0000-0000-00007952987a";
        let settings = format!("{user}/SettingsProfileSettings~0b4e25fca06268d0/v5/0");
        put(&mine.join(SLOT), "my progress");
        put(&mine.join(&settings), "my settings");
        put(&theirs.join(SLOT), "their progress");
        put(&theirs.join(&settings), "their settings");
        // Export: no settings in the zip.
        let out = export(&mine, &share, "save").unwrap();
        let names: Vec<String> = zip::read(&std::fs::read(&out).unwrap()).unwrap().into_iter().map(|e| e.0).collect();
        assert!(names.iter().any(|n| n == SLOT), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("SettingsProfileSettings")), "{names:?}");
        // Import: their progress replaced, their settings kept.
        stage(&theirs, &share, "save.zip").unwrap();
        apply(&theirs, &share, "t").unwrap();
        assert_eq!(read(&theirs.join(SLOT)), "my progress");
        assert_eq!(read(&theirs.join(&settings)), "their settings");
        // A zip made before settings were left out: they are passed over on import.
        let older = zip::write(&[(SLOT.to_owned(), b"old progress".to_vec()), (settings.clone(), b"old settings".to_vec())], (0, 0)).unwrap();
        std::fs::write(share.join("older.zip"), older).unwrap();
        stage(&theirs, &share, "older.zip").unwrap();
        apply(&theirs, &share, "t2").unwrap();
        assert_eq!(read(&theirs.join(SLOT)), "old progress");
        assert_eq!(read(&theirs.join(&settings)), "their settings");
        for f in [mine, theirs, share] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    #[test]
    fn nothing_to_export_or_import_is_refused() {
        let (data, share) = (folder("empty"), folder("share-empty"));
        assert!(export(&data, &share, "x").is_err());
        std::fs::create_dir_all(share.join("not a save")).unwrap();
        std::fs::write(share.join("notes.txt"), "x").unwrap();
        assert!(exports(&share).is_empty());
        assert!(stage(&data, &share, "not a save").is_err());
        assert!(!staged(&data));
        // A save folder put in Saves as it is (the first test build's exports) still imports.
        put(&share.join("old export").join(SLOT), "old");
        assert_eq!(exports(&share), ["old export"]);
        stage(&data, &share, "old export").unwrap();
        apply(&data, &share, "t").unwrap();
        assert_eq!(read(&data.join(SLOT)), "old");
        for f in [data, share] {
            let _ = std::fs::remove_dir_all(f);
        }
    }
}
