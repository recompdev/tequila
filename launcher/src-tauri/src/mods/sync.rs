//! The native engine runs in `native\` and reads `plugins\`, `scripts\` and data
//! files from there. Whatever installed a mod into the folders beside the
//! launcher, Play mirrors it into `native\`, by folder and file type only.
//! What it copied is written down, so that a copy follows its mod and goes with it.
//! (Which folders a mod loader needs, and that copies must go: recompdev/tequila#613 by SPIN0ZAi.)

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::{ErrorKind, Read},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};
use larp_modman::{OFF_MARKER, REMOVED_DIR, is_disabled_dir};
use serde::{Deserialize, Serialize};

use super::install;

/// The DLLs beside the launcher that `native\` may hold a copy of.
const RUNTIMES: [&str; 3] = ["vise_core.dll", "ViceHook.dll", "xinput1_4.dll"];
/// The folders that a player may keep elsewhere and that need no mod loader.
const CONTENT: [&str; 3] = ["plugins", "scripts", "mods"];
const BACKUPS: &str = "ModLibrary/sync-backup";
/// The file that switches a mod's package off, and the list of those seen in both places.
const MARKER: &str = "disabled.txt";
const MARKERS: &str = "ModLibrary/sync-markers.json";
/// The copies this made, by their lowercased place.
const COPIES: &str = "ModLibrary/sync-copies.json";
/// The mod loaders that read data, packages and profiles from beside the running program.
const LOADERS: [&str; 2] = ["native/vise_core.dll", "native/ViceHook.dll"];
/// File times this close are taken to be the same.
const SLACK: Duration = Duration::from_secs(2);

/// What a sync did. Paths are relative to the installation folder.
#[derive(Debug, Default)]
pub struct SyncReport {
    pub copied: Vec<String>,
    pub updated: Vec<String>,
    pub parked: Vec<String>,
    /// Copies whose mod is gone.
    pub removed: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Tree {
    /// `plugins\` and `scripts\`: everything, kept up to date and parked.
    Code,
    /// `mods\`: data files that `native\` does not have yet.
    Data,
    /// `profiles\`: the `.json` files in the folder itself.
    Profiles,
}

/// How a file gets to `native\`.
#[derive(Clone, Copy, PartialEq)]
enum How {
    /// A newer one replaces what is there.
    Update,
    /// Only where nothing is, or a copy of ours.
    Missing,
    /// As `Missing`, without taking room twice where the drive can do that.
    Link,
}

/// A copy as it was made. One that looks different now is somebody else's.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Made {
    rel: String,
    len: u64,
    /// The file's time in milliseconds.
    time: u64,
}

impl Made {
    fn of(rel: &str, meta: &fs::Metadata) -> Self {
        let time = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        Made {
            rel: rel.to_owned(),
            len: meta.len(),
            time: time.map_or(0, |time| time.as_millis() as u64),
        }
    }
}

fn read_copies(root: &Path) -> Result<BTreeMap<String, Made>> {
    match fs::read(root.join(COPIES)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error.into()),
    }
}

/// The lowercased places of the copies in `native\` that a sync made.
pub(super) fn copies(root: &Path) -> HashSet<String> {
    read_copies(root).unwrap_or_default().into_keys().collect()
}

/// Brings `native\` up to date with the folders beside it. One file that cannot
/// be handled is reported and the rest goes on.
pub fn sync_native_mirror(root: &Path) -> Result<SyncReport, String> {
    let mut sync = Sync {
        root,
        stamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |age| age.as_millis()),
        report: SyncReport::default(),
        owned: super::library::owned(root),
        made: BTreeMap::new(),
        loader: LOADERS.iter().any(|dll| root.join(dll).is_file()),
    };
    if !root.join("native").is_dir() {
        return Ok(sync.report);
    }
    install::check_writable(&root.join("native")).map_err(|error| format!("{error:#}"))?;
    // (With a damaged list nothing is taken for a copy of ours, so nothing is taken away.)
    let before = match read_copies(root) {
        Ok(made) => made,
        Err(error) => {
            sync.failed(COPIES, &error);
            BTreeMap::new()
        }
    };
    sync.made = before.clone();
    for (name, tree) in [
        ("plugins", Tree::Code),
        ("scripts", Tree::Code),
        ("mods", Tree::Data),
        ("packages", Tree::Code),
        ("MissionReplay", Tree::Code),
        ("profiles", Tree::Profiles),
    ] {
        let linked = || root.join(name).symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink());
        if !CONTENT.contains(&name) && (!sync.loader || linked()) {
            continue;
        }
        let source = root.join(name);
        // A content folder linked from elsewhere is followed, but not into the game folder.
        match install::linked_content_folder(root, name) {
            Ok(_) if source.is_dir() => sync.folder(&source, name, tree),
            Ok(_) => {}
            Err(error) => sync.failed(name, &error),
        }
    }
    if let Err(error) = sync.markers() {
        sync.failed(MARKERS, &error);
    }
    sync.take_away();
    if sync.made != before
        && let Err(error) = sync.write_copies()
    {
        sync.failed(COPIES, &error);
    }
    for name in RUNTIMES {
        let (source, native) = (root.join(name), format!("native/{name}"));
        if source.is_file() && root.join(&native).is_file() {
            sync.file(&source, &native, How::Update);
        }
    }
    Ok(sync.report)
}

/// The sync before Play. It logs what it did and never stops the start.
pub(crate) fn before_play(root: &Path) {
    let report = match sync_native_mirror(root) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("launcher: the native folder was not synced: {error}");
            return;
        }
    };
    let SyncReport {
        copied,
        updated,
        parked,
        removed,
        errors,
    } = &report;
    if copied.len() + updated.len() + parked.len() + removed.len() + errors.len() > 0 {
        eprintln!(
            "launcher: native folder sync: {} copied, {} updated, {} parked, {} removed, {} failed",
            copied.len(),
            updated.len(),
            parked.len(),
            removed.len(),
            errors.len()
        );
    }
    for error in errors.iter().take(5) {
        eprintln!("launcher: native folder sync: {error}");
    }
}

struct Sync<'a> {
    root: &'a Path,
    stamp: u128,
    report: SyncReport,
    /// The library's files, lowercased. It places and switches those itself.
    owned: HashSet<String>,
    made: BTreeMap<String, Made>,
    /// A mod loader is beside Native.
    loader: bool,
}

impl Sync<'_> {
    fn failed(&mut self, rel: &str, error: &anyhow::Error) {
        self.report.errors.push(format!("{rel}: {error:#}"));
    }

    /// The names in `dir`, without links, and whether each is a folder.
    fn entries(&mut self, dir: &Path, rel: &str) -> Vec<(String, bool)> {
        let listed = (|| -> Result<Vec<(String, bool)>> {
            let mut found = Vec::new();
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_symlink() {
                    continue;
                }
                if let Ok(name) = entry.file_name().into_string() {
                    found.push((name, kind.is_dir()));
                }
            }
            found.sort();
            Ok(found)
        })();
        listed.unwrap_or_else(|error| {
            self.failed(rel, &error);
            Vec::new()
        })
    }

    /// `rel` is the place of `source` from the installation folder, with `/`.
    fn folder(&mut self, source: &Path, rel: &str, tree: Tree) {
        for (name, is_dir) in self.entries(source, rel) {
            let from = source.join(&name);
            let child = format!("{rel}/{name}");
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            if is_disabled_dir(&name) {
                if is_dir && tree == Tree::Code {
                    self.park(source, &name, rel);
                }
            } else if is_dir {
                if tree == Tree::Profiles {
                    continue;
                }
                let served = tree == Tree::Data && (is(REMOVED_DIR) || rel == "mods" && is("rpf"));
                if !served {
                    self.folder(&from, &child, tree);
                }
            } else {
                let of = |types: &[&str]| install::has_extension(&name, types);
                let how = match tree {
                    Tree::Code => (!of(&["bak", "log", "tmp"])).then_some(How::Update),
                    Tree::Profiles => of(&["json"]).then_some(How::Update),
                    Tree::Data if is("state.json") || is(OFF_MARKER) => None,
                    Tree::Data if of(&["txt", "ini", "json"]) => Some(How::Missing),
                    Tree::Data => (self.loader && super::library::asset(&child)).then_some(How::Link),
                };
                if let Some(how) = how {
                    self.file(&from, &format!("native/{child}"), how);
                }
            }
        }
    }

    /// Copies `source` to `rel` if nothing or an older copy of ours is there, or as `how` says.
    fn file(&mut self, source: &Path, rel: &str, how: How) {
        if let Err(error) = self.try_file(source, rel, how) {
            self.failed(rel, &error);
        }
    }

    fn try_file(&mut self, source: &Path, rel: &str, how: How) -> Result<()> {
        let dest = self.root.join(rel);
        let old = match dest.symlink_metadata() {
            Ok(meta) => Some(meta),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let key = rel.to_lowercase();
        if old.is_some() && self.owned.contains(&key) {
            self.made.remove(&key);
            return Ok(());
        }
        let now = Made::of(rel, &fs::metadata(source)?);
        let made = self.made.get(&key);
        // A copy that is as it was made follows its source, to an older file too.
        let ours = old.as_ref().is_some_and(|old| {
            old.is_file() && made.is_some_and(|made| (made.len, made.time) == size_and_time(old))
        });
        if let Some(old) = old.as_ref().filter(|_| made.is_some())
            && old.is_file()
            && size_and_time(old) == (now.len, now.time)
        {
            // (Also a linked one whose source was written over in its place.)
            self.made.insert(key, now);
            return Ok(());
        }
        // Times first: most files are unchanged and need not be read.
        if let Some(old) = old.as_ref().filter(|_| !ours) {
            let newer = how == How::Update
                && old.is_file()
                && fs::metadata(source)?
                    .modified()?
                    .duration_since(old.modified()?)
                    .is_ok_and(|by| by >= SLACK);
            if !newer || same_bytes(source, &dest)? {
                return Ok(());
            }
        }
        let dest = install::target(self.root, rel)?;
        if old.is_some() && !(ours && how == How::Link) {
            copy(&dest, &self.backup(rel)?).context("Saving the replaced file")?;
        }
        if how != How::Link || self.link(source, &dest).is_err() {
            copy(source, &dest)?;
        }
        // (A marker has rules of its own: see `markers`. The runtimes are never taken away.)
        if !install::same(install::file_part(rel), MARKER) && rel.matches('/').count() > 1 {
            self.made.insert(key, Made::of(rel, &fs::metadata(&dest)?));
        }
        if old.is_some() {
            self.report.updated.push(rel.to_owned());
        } else {
            self.report.copied.push(rel.to_owned());
        }
        Ok(())
    }

    /// The same file under a second name, put over what is at `dest`.
    fn link(&self, source: &Path, dest: &Path) -> Result<()> {
        let folder = dest.parent().context("No folder")?;
        fs::create_dir_all(folder)?;
        let part = folder.join(format!(".sync-{}.tmp", self.stamp));
        fs::hard_link(source, &part)?;
        fs::rename(&part, dest).inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })?;
        Ok(())
    }

    /// Takes the copies of files that are gone out of `native\`. One that was changed
    /// there stays. Plugins and scripts go to the backups, as they may hold settings.
    fn take_away(&mut self) {
        for (key, made) in self.made.clone() {
            match self.try_take_away(&key, &made) {
                Ok(false) => {}
                Ok(true) => {
                    self.made.remove(&key);
                }
                Err(error) => self.failed(&made.rel, &error),
            }
        }
    }

    /// Whether the copy is no longer one of ours.
    fn try_take_away(&mut self, key: &str, made: &Made) -> Result<bool> {
        let Some(rel) = made.rel.strip_prefix("native/").filter(|rel| {
            made.rel.to_lowercase() == key && !rel.split('/').any(|part| matches!(part, "" | "." | "..") || part.contains(['\\', ':']))
        }) else {
            return Ok(true);
        };
        let Some((top, _)) = rel.split_once('/') else {
            return Ok(true);
        };
        let missing = |path: &Path| path.symlink_metadata().is_err_and(|error| error.kind() == ErrorKind::NotFound);
        let native = self.root.join(&made.rel);
        if missing(&native) || self.owned.contains(key) {
            return Ok(true);
        }
        // A link to a drive that is not there says nothing about the mods on it.
        let folder = self.root.join(top);
        if !(folder.is_dir() || missing(&folder)) || !missing(&self.root.join(rel)) {
            return Ok(false);
        }
        let place = install::target(self.root, &made.rel)?;
        let meta = fs::symlink_metadata(&place)?;
        if !meta.is_file() || size_and_time(&meta) != (made.len, made.time) {
            return Ok(true);
        }
        if install::same(top, "mods") {
            fs::remove_file(&place)?;
        } else {
            let backup = self.backup(&made.rel)?;
            fs::create_dir_all(backup.parent().context("No folder")?)?;
            fs::rename(&place, backup)?;
        }
        // The folders it leaves empty, up to `native\plugins` and the like.
        let top = self.root.join("native").join(top);
        for folder in place.ancestors().skip(1).take_while(|folder| *folder != top) {
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
        self.report.removed.push(made.rel.clone());
        Ok(true)
    }

    fn write_copies(&self) -> Result<()> {
        let list = install::target(self.root, COPIES)?;
        let folder = list.parent().context("No folder")?;
        fs::create_dir_all(folder)?;
        let mut part = tempfile::NamedTempFile::new_in(folder)?;
        serde_json::to_writer(&mut part, &self.made)?;
        part.persist(list)?;
        Ok(())
    }

    /// Takes the disable markers out of `native\mods` that were removed beside it. Only
    /// ones seen in both places before count: others were put into `native\` by hand.
    fn markers(&mut self) -> Result<()> {
        if !self.root.join("mods").is_dir() {
            return Ok(());
        }
        let list = self.root.join(MARKERS);
        let seen: BTreeSet<String> = match fs::read(&list) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == ErrorKind::NotFound => BTreeSet::new(),
            Err(error) => return Err(error.into()),
        };
        let mut both = BTreeSet::new();
        self.find_markers("mods", &mut both);
        for rel in seen.difference(&both) {
            let source = self.root.join(rel);
            let gone = source
                .symlink_metadata()
                .is_err_and(|error| error.kind() == ErrorKind::NotFound);
            // With the whole folder gone, the native copy of the mod stays switched off.
            if !rel.starts_with("mods/") || !gone || !source.parent().is_some_and(Path::is_dir) {
                continue;
            }
            let from = format!("native/{rel}");
            if !self.root.join(&from).is_file() {
                continue;
            }
            let from_path = install::target(self.root, &from)?;
            let backup = self.backup(&from)?;
            fs::create_dir_all(backup.parent().context("No folder")?)?;
            fs::rename(from_path, backup)?;
            self.report.parked.push(from);
        }
        if both != seen {
            let list = install::target(self.root, MARKERS)?;
            fs::create_dir_all(list.parent().context("No folder")?)?;
            fs::write(list, serde_json::to_vec(&both)?)?;
        }
        Ok(())
    }

    /// The disable markers below `rel` that `native\` has too.
    fn find_markers(&mut self, rel: &str, found: &mut BTreeSet<String>) {
        for (name, is_dir) in self.entries(&self.root.join(rel), rel) {
            let child = format!("{rel}/{name}");
            if is_dir {
                if !is_disabled_dir(&name) && !name.eq_ignore_ascii_case(REMOVED_DIR) {
                    self.find_markers(&child, found);
                }
            } else if name.eq_ignore_ascii_case(MARKER)
                && self.root.join("native").join(&child).is_file()
            {
                found.insert(child);
            }
        }
    }

    /// A free place for the file at `rel` among this run's backups.
    fn backup(&self, rel: &str) -> Result<std::path::PathBuf> {
        let place = install::target(self.root, &format!("{BACKUPS}/{}/{rel}", self.stamp))?;
        ensure!(!place.exists(), "A backup of this file is already there");
        Ok(place)
    }

    /// Parks the native copy of each mod that waits in the disabled folder
    /// `source\dir` and has no enabled copy beside it.
    fn park(&mut self, source: &Path, dir: &str, rel: &str) {
        for (name, _) in self.entries(&source.join(dir), rel) {
            let enabled = source.join(&name).symlink_metadata();
            if !enabled.is_err_and(|error| error.kind() == ErrorKind::NotFound)
                || install::has_extension(&name, &["bak", "log"])
                || is_disabled_dir(&name)
            {
                continue;
            }
            let from = format!("native/{rel}/{name}");
            let to = format!("native/{rel}/{}/{name}", dir.to_ascii_lowercase());
            if let Err(error) = self.try_park(&from, &to) {
                self.failed(&from, &error);
            }
        }
    }

    fn try_park(&mut self, from: &str, to: &str) -> Result<()> {
        let place = from.to_lowercase();
        let inside = format!("{place}/");
        if self.owned.contains(&place) || self.owned.iter().any(|f| f.starts_with(&inside)) {
            return Ok(());
        }
        if self.root.join(from).symlink_metadata().is_err() {
            return Ok(());
        }
        let source = install::target(self.root, from)?;
        let dest = install::target(self.root, to)?;
        // An older parked copy moves to the backups first.
        if dest.symlink_metadata().is_ok() {
            let backup = self.backup(to)?;
            fs::create_dir_all(backup.parent().context("No folder")?)?;
            fs::rename(&dest, backup)?;
        }
        fs::create_dir_all(dest.parent().context("No folder")?)?;
        fs::rename(source, dest)?;
        self.report.parked.push(from.to_owned());
        Ok(())
    }
}

/// Copies beside `dest` and then renames, so that a failed copy leaves no half
/// file that would pass for a newer one. The file time is kept.
fn copy(source: &Path, dest: &Path) -> Result<()> {
    let folder = dest.parent().context("No folder")?;
    fs::create_dir_all(folder)?;
    let part = tempfile::NamedTempFile::new_in(folder)?.into_temp_path();
    fs::copy(source, &part)?;
    part.persist(dest)?;
    Ok(())
}

fn size_and_time(meta: &fs::Metadata) -> (u64, u64) {
    let made = Made::of("", meta);
    (made.len, made.time)
}

fn same_bytes(a: &Path, b: &Path) -> Result<bool> {
    let (mut a, mut b) = (fs::File::open(a)?, fs::File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0; 64 * 1024], vec![0; 64 * 1024]);
    loop {
        let read = a.read(&mut left)?;
        if read == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..read])?;
        if left[..read] != right[..read] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, rel: &str, data: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    fn aged(root: &Path, rel: &str, data: &str, seconds: u64) {
        put(root, rel, data);
        let time = SystemTime::now() - Duration::from_secs(seconds);
        let file = fs::File::options()
            .write(true)
            .open(root.join(rel))
            .unwrap();
        file.set_modified(time).unwrap();
    }

    fn read(root: &Path, rel: &str) -> String {
        fs::read_to_string(root.join(rel)).unwrap()
    }

    fn run(root: &Path) -> SyncReport {
        let report = sync_native_mirror(root).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        report
    }

    #[test]
    fn nothing_happens_without_a_native_folder() {
        let temp = tempfile::tempdir().unwrap();
        put(temp.path(), "plugins/a.asi", "a");
        assert!(run(temp.path()).copied.is_empty());
        assert!(!temp.path().join("native").exists());
    }

    #[test]
    fn missing_files_are_copied_from_every_subfolder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("native")).unwrap();
        let files = [
            "plugins/a.asi",
            "plugins/a/data/b.json",
            "scripts/lib/foo.luau",
        ];
        for rel in files {
            put(root, rel, rel);
        }
        assert_eq!(run(root).copied.len(), files.len());
        for rel in files {
            assert_eq!(read(root, &format!("native/{rel}")), rel);
        }
        let again = run(root);
        assert!(again.copied.is_empty() && again.updated.is_empty());
    }

    #[test]
    fn disabled_folders_backups_and_logs_stay_behind() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("native")).unwrap();
        let files = [
            "plugins/disabled/a.asi",
            "plugins/.Disabled/b.asi",
            "scripts/lib/DISABLED/c.luau",
            "plugins/d.asi.bak",
            "plugins/e.asi.pre-vise.bak",
            "scripts/f.log",
        ];
        for rel in files {
            put(root, rel, rel);
        }
        assert!(run(root).copied.is_empty());
        for rel in files {
            assert!(!root.join("native").join(rel).exists(), "{rel}");
        }
    }

    #[test]
    fn a_parked_mod_is_parked_in_native_too() {
        for dir in [".disabled", "disabled"] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path();
            put(root, &format!("plugins/{dir}/x.asi"), "root");
            put(root, "native/plugins/x.asi", "native");
            // An older parked copy is kept among the backups.
            put(root, &format!("native/plugins/{dir}/x.asi"), "older");
            // Both enabled and parked beside the launcher: left enabled.
            put(root, &format!("plugins/{dir}/y.asi"), "old");
            put(root, "plugins/y.asi", "y");
            put(root, "native/plugins/y.asi", "y");

            assert_eq!(run(root).parked, ["native/plugins/x.asi"]);
            assert!(!root.join("native/plugins/x.asi").exists());
            assert_eq!(read(root, &format!("native/plugins/{dir}/x.asi")), "native");
            assert_eq!(read(root, "native/plugins/y.asi"), "y");
            let stamp = fs::read_dir(root.join(BACKUPS)).unwrap().next().unwrap();
            let kept = stamp
                .unwrap()
                .path()
                .join(format!("native/plugins/{dir}/x.asi"));
            assert_eq!(fs::read_to_string(kept).unwrap(), "older");
        }
    }

    #[test]
    fn only_a_newer_root_file_replaces_the_native_one() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for rel in ["plugins/new.asi", "vise_core.dll"] {
            aged(root, rel, "root", 10);
            aged(root, &format!("native/{rel}"), "before", 100);
        }
        aged(root, "scripts/kept.luau", "root", 100);
        aged(root, "native/scripts/kept.luau", "native", 10);
        // A runtime that native does not have is not added.
        put(root, "xinput1_4.dll", "root");

        let report = run(root);
        assert_eq!(
            report.updated,
            ["native/plugins/new.asi", "native/vise_core.dll"]
        );
        assert_eq!(read(root, "native/plugins/new.asi"), "root");
        assert_eq!(read(root, "native/vise_core.dll"), "root");
        assert_eq!(read(root, "native/scripts/kept.luau"), "native");
        assert!(!root.join("native/xinput1_4.dll").exists());
        let stamp = fs::read_dir(root.join(BACKUPS)).unwrap().next().unwrap();
        let kept = stamp.unwrap().path().join("native/plugins/new.asi");
        assert_eq!(fs::read_to_string(kept).unwrap(), "before");
    }

    #[test]
    fn library_files_are_neither_replaced_nor_parked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(
            root,
            "ModLibrary/state.json",
            r#"{"packages":{"a":{"id":"a","title":"A","version":"1","enabled":true,"manual":false,
                "files":{"native/plugins/New.asi":"","native/plugins/kept.asi":""}}}}"#,
        );
        aged(root, "plugins/New.asi", "root", 10);
        aged(root, "native/plugins/New.asi", "library", 100);
        // A stale parked copy beside the launcher.
        put(root, "plugins/disabled/kept.asi", "old");
        put(root, "native/plugins/kept.asi", "library");

        let report = run(root);
        assert!(report.updated.is_empty() && report.parked.is_empty());
        assert_eq!(read(root, "native/plugins/New.asi"), "library");
        assert_eq!(read(root, "native/plugins/kept.asi"), "library");
    }

    #[test]
    fn a_removed_disable_marker_is_removed_from_native_too() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("native")).unwrap();
        let marker = "mods/compat/a/disabled.txt";
        put(root, marker, "");
        put(root, "native/mods/compat/b/disabled.txt", "by hand");
        put(root, "mods/compat/b/data.json", "{}");
        run(root);
        assert!(root.join("native").join(marker).is_file());
        fs::remove_file(root.join(marker)).unwrap();
        run(root);
        assert!(!root.join("native").join(marker).exists());
        assert!(root.join("native/mods/compat/b/disabled.txt").is_file());
    }

    #[test]
    fn a_folder_holding_library_files_is_not_parked() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(
            root,
            "ModLibrary/state.json",
            r#"{"packages":{"a":{"id":"a","title":"A","version":"1","enabled":true,"manual":false,
                "files":{"native/plugins/pack/a.asi":""}}}}"#,
        );
        put(root, "plugins/disabled/pack/old.asi", "old");
        put(root, "native/plugins/pack/a.asi", "library");
        assert!(run(root).parked.is_empty());
        assert!(root.join("native/plugins/pack/a.asi").is_file());
    }

    const LOADED: [&str; 9] = [
        "mods/stream/addon/court.zcd",
        "mods/textures/ad.dgtex",
        "mods/fonts/a.ttf",
        "mods/doom/doom.costume",
        "mods/doom/body.ttpf",
        "packages/preview/mod.json",
        "packages/preview/ui/a.png",
        "MissionReplay/stages.txt",
        "profiles/tennis.json",
    ];

    #[test]
    fn a_mod_loader_gets_its_data_packages_and_profiles() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("native")).unwrap();
        for rel in LOADED {
            put(root, rel, rel);
        }
        let other = [
            "mods/code.asi",
            "mods/pack/code.dll",
            "mods/rpf/big.rpf",
            "mods/disabled/off.costume",
            "mods/removed/old.ttpf",
            "mods/stream/disabled/off.zcd",
            "packages/preview/run.log",
            "profiles/deep/a.json",
            "profiles/notes.txt",
        ];
        for rel in other {
            put(root, rel, rel);
        }
        assert!(run(root).copied.is_empty(), "there is no loader");
        put(root, "native/ViceHook.dll", "loader");
        assert_eq!(run(root).copied.len(), LOADED.len());
        for rel in LOADED {
            assert_eq!(read(root, &format!("native/{rel}")), rel);
        }
        for rel in other {
            assert!(!root.join("native").join(rel).exists(), "{rel}");
        }
        assert!(run(root).copied.is_empty());
    }

    #[test]
    fn a_copy_goes_with_its_mod_and_other_files_stay() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(root, "native/vise_core.dll", "loader");
        put(root, "native/plugins/menu.asi", "its own");
        put(root, "native/mods/stream/mine.zcd", "by hand");
        put(root, "plugins/menu.asi", "another");
        aged(root, "plugins/menu.asi", "another", 100);
        put(root, "plugins/shop.asi", "shop");
        put(root, "plugins/shop/edited.ini", "a=1");
        for rel in LOADED {
            put(root, rel, rel);
        }
        run(root);
        put(root, "native/plugins/shop/edited.ini", "a=22");
        for name in ["plugins", "mods", "packages", "MissionReplay", "profiles"] {
            fs::remove_dir_all(root.join(name)).unwrap();
        }
        let report = run(root);
        assert_eq!(report.removed.len(), LOADED.len() + 1, "{:?}", report.removed);
        for rel in LOADED {
            assert!(!root.join("native").join(rel).exists(), "{rel}");
        }
        assert!(!root.join("native/packages/preview").exists());
        assert!(!root.join("native/plugins/shop.asi").exists());
        assert_eq!(read(root, "native/plugins/menu.asi"), "its own");
        assert_eq!(read(root, "native/plugins/shop/edited.ini"), "a=22");
        assert_eq!(read(root, "native/mods/stream/mine.zcd"), "by hand");
        // What may hold settings waits in the backups.
        let kept = fs::read_dir(root.join(BACKUPS)).unwrap().any(|stamp| {
            stamp.unwrap().path().join("native/plugins/shop.asi").is_file()
        });
        assert!(kept);
        assert!(run(root).removed.is_empty());
    }

    #[test]
    fn a_copy_follows_an_older_version_but_not_over_a_changed_one() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(root, "native/vise_core.dll", "loader");
        for rel in ["plugins/a.asi", "plugins/b.asi", "mods/stream/a.zcd"] {
            put(root, rel, "new");
        }
        run(root);
        put(root, "native/plugins/b.asi", "changed there");
        for rel in ["plugins/a.asi", "plugins/b.asi", "mods/stream/a.zcd"] {
            fs::remove_file(root.join(rel)).unwrap();
            aged(root, rel, "older", 1000);
        }
        assert_eq!(run(root).updated.len(), 2);
        assert_eq!(read(root, "native/plugins/a.asi"), "older");
        assert_eq!(read(root, "native/mods/stream/a.zcd"), "older");
        assert_eq!(read(root, "native/plugins/b.asi"), "changed there");
        // Written over in its place, which a linked copy shows at once.
        put(root, "mods/stream/a.zcd", "third");
        #[cfg(windows)]
        assert_eq!(read(root, "native/mods/stream/a.zcd"), "third", "one file with two names");
        run(root);
        assert_eq!(read(root, "native/mods/stream/a.zcd"), "third");
        fs::remove_file(root.join("mods/stream/a.zcd")).unwrap();
        assert_eq!(run(root).removed, ["native/mods/stream/a.zcd"]);
    }

    #[test]
    fn nothing_is_taken_away_by_a_damaged_or_foreign_list_or_a_lost_drive() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(root, "native/vise_core.dll", "loader");
        put(root, "outside.txt", "keep");
        put(root, COPIES, "{broken");
        put(root, "native/scripts/a.luau", "a");
        let report = sync_native_mirror(root).unwrap();
        assert_eq!(report.errors.len(), 1);
        assert_eq!(read(root, COPIES), "{broken");

        let outside = fs::metadata(root.join("outside.txt")).unwrap();
        let rel = "native/mods/../../outside.txt";
        let list = BTreeMap::from([(rel.to_owned(), Made::of(rel, &outside))]);
        put(root, COPIES, &serde_json::to_string(&list).unwrap());
        assert!(run(root).removed.is_empty());
        assert_eq!(read(root, "outside.txt"), "keep");

        #[cfg(windows)]
        {
            let drive = tempfile::tempdir().unwrap();
            let real = drive.path().join("scripts");
            install::junction(&root.join("scripts"), &real);
            put(&real, "b.luau", "b");
            assert_eq!(run(root).copied, ["native/scripts/b.luau"]);
            fs::remove_dir_all(&real).unwrap();
            assert!(sync_native_mirror(root).unwrap().removed.is_empty());
            assert_eq!(read(root, "native/scripts/b.luau"), "b");
        }
    }

    #[test]
    fn a_disable_marker_stays_when_the_mod_is_gone() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        put(root, "native/mods/compat/a/data.bin", "by hand");
        put(root, "mods/compat/a/disabled.txt", "");
        run(root);
        fs::remove_dir_all(root.join("mods/compat/a")).unwrap();
        run(root);
        assert!(root.join("native/mods/compat/a/disabled.txt").is_file());
    }

    #[test]
    fn only_missing_data_files_are_copied_from_mods() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let wanted = [
            "mods/data_places.txt",
            "mods/pack/set.ini",
            "mods/pack/a.json",
        ];
        let other = [
            "mods/rpf/list.txt",
            "mods/all-off.txt",
            "mods/pack/state.json",
            "mods/removed/a.json",
            "mods/disabled/b.ini",
            "mods/pack/code.dll",
        ];
        for rel in wanted.into_iter().chain(other) {
            put(root, rel, "root");
        }
        aged(root, "native/mods/pack/set.ini", "native", 100);

        assert_eq!(run(root).copied.len(), 2);
        assert_eq!(read(root, "native/mods/data_places.txt"), "root");
        assert_eq!(read(root, "native/mods/pack/a.json"), "root");
        assert_eq!(read(root, "native/mods/pack/set.ini"), "native");
        for rel in other {
            assert!(!root.join("native").join(rel).exists(), "{rel}");
        }
    }
}
