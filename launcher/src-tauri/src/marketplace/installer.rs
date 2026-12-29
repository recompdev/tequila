//! Installs, switches and removes marketplace mods. `marketplace-installed.json`
//! has every file of each, with its SHA-256; only those are ever touched again.
//!
//! The Mods page works on the same `mods\` folder, so where a mod's files are is
//! always read from the disk: a mod switched off or removed there is switched
//! off or gone here too. What is not a `.dll` or `.asi` in `mods\` cannot be
//! switched there; a disabled mod's scripts wait in a folder of `mods\disabled\`,
//! which nothing loads.
//!
//! Each change is made completely or taken back.

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use larp_modman::{DISABLED_DIR, mod_kind};
use serde::{Deserialize, Serialize};

use super::{
    cache::write_json,
    layout::{Unpacked, LOADER_FOLDERS, check_place},
    transfer::hash_file,
    types::{
        Conflict, InstallReport, InstalledMarketplaceMod, ModFile, ModKey, Places, StoredMod,
    },
};
use crate::mods::install::{
    SETTINGS, Step, Undo, check_writable, copy, has_extension, move_to_removed, same, target,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    mods: Vec<Entry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub key: ModKey,
    /// The folder of the tequila.exe it was installed for.
    root: PathBuf,
    title: String,
    author: String,
    pub version: Option<String>,
    pub variant: String,
    pub file_id: String,
    pub file_name: String,
    pub file_date: Option<String>,
    pub archive_sha256: String,
    /// Whom it is from, also when that source is no longer there.
    source_name: String,
    page_url: Option<String>,
    installed_at: u64,
    files: Vec<Owned>,
    /// Folders made for it. They go with it once they are empty.
    folders: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Owned {
    /// Its place while the mod is enabled, from `root`, with `/`.
    path: String,
    sha256: String,
}

const VERSION: u32 = 1;

impl Manifest {
    fn read(path: &Path) -> Result<Self> {
        let bytes = match fs::read(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Manifest {
                    version: VERSION,
                    mods: Vec::new(),
                });
            }
            bytes => bytes.context("Reading marketplace-installed.json")?,
        };
        let manifest: Manifest = serde_json::from_slice(&bytes)
            .context("marketplace-installed.json is damaged. Rename it to start a new one")?;
        ensure!(
            manifest.version == VERSION,
            "marketplace-installed.json was written by another version of the launcher"
        );
        // (Anyone can edit the file: no path in it is taken on trust.)
        for entry in &manifest.mods {
            for file in &entry.files {
                check_place(&file.path).context("marketplace-installed.json is damaged")?;
            }
        }
        Ok(manifest)
    }

    fn at(&self, places: &Places, key: &ModKey) -> Option<usize> {
        self.mods
            .iter()
            .position(|entry| entry.key == *key && entry.root == places.root)
    }
}

/// A `.dll` or `.asi` directly in `mods\`: what the Mods page lists.
fn listed(path: &str) -> Option<&str> {
    let name = path.strip_prefix("mods/")?;
    (!name.contains('/') && mod_kind(Path::new(name)).is_some()).then_some(name)
}

impl Entry {
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Where a file waits while the mod is disabled. None: it stays where it is,
    /// as the settings and the folder of a listed mod do.
    fn waiting(&self, path: &str) -> Option<String> {
        if let Some(name) = listed(path) {
            return Some(format!("mods/{DISABLED_DIR}/{name}"));
        }
        let with_listed = self.files.iter().any(|file| listed(&file.path).is_some());
        if path.starts_with("mods/") && with_listed {
            return None;
        }
        Some(format!("mods/{DISABLED_DIR}/{}/{path}", self.waiting_room()))
    }

    fn waiting_room(&self) -> String {
        format!("marketplace-{}", self.key)
    }

    /// Where a file is now, and whether that is its place as an enabled one.
    fn locate(&self, path: &str) -> Result<Option<(PathBuf, bool)>> {
        let own = target(&self.root, path)?;
        if own.is_file() {
            return Ok(Some((own, true)));
        }
        let Some(waiting) = self.waiting(path) else {
            return Ok(None);
        };
        let waiting = target(&self.root, &waiting)?;
        Ok(waiting.is_file().then_some((waiting, false)))
    }

    /// None when nothing of it is left. Any part that can be switched and is in
    /// its place makes it an enabled one.
    fn enabled(&self) -> Result<Option<bool>> {
        let (mut found, mut enabled, mut switches) = (false, false, false);
        for file in &self.files {
            if let Some((_, on)) = self.locate(&file.path)? {
                found = true;
                if self.waiting(&file.path).is_some() {
                    switches = true;
                    enabled |= on;
                }
            }
        }
        // (Only settings are left of a mod removed on the Mods page.)
        Ok((found && switches).then_some(enabled))
    }

    fn shown(&self, enabled: bool) -> InstalledMarketplaceMod {
        InstalledMarketplaceMod {
            key: self.key.clone(),
            source_name: self.source_name.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            version: self.version.clone(),
            variant: self.variant.clone(),
            enabled,
            installed_at: self.installed_at,
            files: self.files.iter().map(|file| file.path.clone()).collect(),
        }
    }
}

/// The mods installed for this tequila.exe that are still there.
pub fn entries(places: &Places) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for entry in Manifest::read(&places.manifest)?.mods {
        if entry.root == places.root && entry.enabled()?.is_some() {
            entries.push(entry);
        }
    }
    Ok(entries)
}

pub fn list(places: &Places) -> Result<Vec<InstalledMarketplaceMod>> {
    let mut shown = Vec::new();
    for entry in entries(places)? {
        if let Some(enabled) = entry.enabled()? {
            shown.push(entry.shown(enabled));
        }
    }
    Ok(shown)
}

/// A file of an installed mod, to show it in its folder.
pub fn first_file(places: &Places, key: &ModKey) -> Result<PathBuf> {
    let entries = entries(places)?;
    let entry = entries
        .iter()
        .find(|entry| entry.key == *key)
        .context("This mod is not installed")?;
    for file in &entry.files {
        if let Some((path, _)) = entry.locate(&file.path)? {
            return Ok(path);
        }
    }
    bail!("This mod is not installed")
}

/// What is installed, and what is known of it.
pub struct New<'a> {
    pub own: &'a StoredMod,
    pub source_name: &'a str,
    pub file: &'a ModFile,
    pub archive_sha256: String,
    pub now: u64,
}

/// Installs a mod, or puts another version in the place of the one there is.
pub fn install(
    places: &Places,
    new: &New,
    unpacked: &Unpacked,
    overwrite: bool,
) -> Result<InstallReport> {
    let root = &places.root;
    let mods_dir = root.join("mods");
    check_writable(&mods_dir)?;
    let mut manifest = Manifest::read(&places.manifest)?;
    let key = &new.own.item.key;
    let old = manifest.at(places, key).map(|at| manifest.mods[at].clone());
    let enabled = match &old {
        Some(old) => old.enabled()?.unwrap_or(true),
        None => true,
    };

    let mut entry = Entry {
        key: key.clone(),
        root: root.clone(),
        title: new.own.item.title.clone(),
        author: new.own.item.author.clone(),
        version: new.file.version.clone(),
        variant: new.file.variant.clone(),
        file_id: new.file.id.clone(),
        file_name: new.file.name.clone(),
        file_date: new.file.date.clone(),
        archive_sha256: new.archive_sha256.clone(),
        source_name: new.source_name.to_owned(),
        page_url: new.own.item.page_url.clone(),
        installed_at: new.now,
        files: unpacked
            .items
            .iter()
            .map(|item| {
                Ok(Owned {
                    path: item.rel.clone(),
                    sha256: hash_file(&item.from)?,
                })
            })
            .collect::<Result<_>>()?,
        folders: Vec::new(),
    };
    let mut report = InstallReport {
        notes: unpacked.notes.clone(),
        file_id: new.file.id.clone(),
        ..InstallReport::default()
    };

    // Whose files are in the way?
    let is_old = |path: &str| {
        old.iter()
            .flat_map(|old| &old.files)
            .any(|file| same(&file.path, path))
    };
    let mut in_the_way = Vec::new();
    for item in unpacked.items.iter().filter(|item| !is_old(&item.rel)) {
        let waiting = listed(&item.rel).map(|name| format!("mods/{DISABLED_DIR}/{name}"));
        for place in std::iter::once(item.rel.clone()).chain(waiting) {
            let path = target(root, &place)?;
            let existing = if path.symlink_metadata().is_ok() {
                Some(path)
            } else {
                #[cfg(not(windows))]
                {
                    path.parent()
                        .zip(path.file_name().and_then(|n| n.to_str()))
                        .and_then(|(parent, wanted)| {
                            fs::read_dir(parent).ok()?.flatten().find_map(|entry| {
                                entry
                                    .file_name()
                                    .to_str()
                                    .is_some_and(|n| n.eq_ignore_ascii_case(wanted))
                                    .then(|| entry.path())
                            })
                        })
                }
                #[cfg(windows)]
                {
                    None
                }
            };
            let Some(path) = existing else {
                continue;
            };
            ensure!(path.is_file(), "{place} is a folder already");
            let owner = manifest.mods.iter().find(|other| {
                other.root == *root && other.files.iter().any(|file| same(&file.path, &item.rel))
            });
            report.conflicts.push(Conflict {
                path: place,
                owner: owner.map(|owner| owner.title.clone()),
            });
            in_the_way.push(path);
        }
    }
    if !report.conflicts.is_empty() && !overwrite {
        report.notes.clear();
        return Ok(report);
    }
    report.conflicts.clear();

    fs::create_dir_all(&mods_dir).context("Creating the mods folder")?;
    // (Dropped last: what is taken back comes out of it.)
    let trash = trash(&mods_dir)?;
    let mut undo = Undo::default();
    let mut kept = Vec::new();
    if let Some(old) = &old {
        kept = clear(old, &trash.0, &mut undo, |path| {
            has_extension(path, SETTINGS) && unpacked.items.iter().any(|item| same(&item.rel, path))
        })?;
        for path in &kept {
            report.notes.push(format!("Kept your existing {path}."));
        }
    }
    for path in in_the_way {
        let now = move_to_removed(&mods_dir, &path)
            .with_context(|| format!("Moving {} away", path.display()))?;
        undo.steps.push(Step::Moved(path, now));
    }
    for item in &unpacked.items {
        if kept.iter().any(|path| same(path, &item.rel)) {
            continue;
        }
        copy(root, item, &target(root, &item.rel)?, false, &mut undo)
            .with_context(|| format!("Copying {}", item.rel))?;
    }
    if !enabled {
        switch(&entry, false, &mut undo)?;
    }

    // A place can only belong to one mod: the last that was put there.
    for other in &mut manifest.mods {
        if other.root == *root && other.key != *key {
            other
                .files
                .retain(|file| !entry.files.iter().any(|own| same(&own.path, &file.path)));
        }
    }
    manifest.mods.retain(|other| {
        !(other.files.is_empty() || (other.key == *key && other.root == *root))
            // Removed on the Mods page.
            && (other.root != *root || !matches!(other.enabled(), Ok(None)))
    });
    let is_new = old.is_none();
    entry.folders = old.into_iter().flat_map(|old| old.folders).collect();
    entry.folders.extend(made_folders(root, &undo));
    entry.folders.sort();
    entry.folders.dedup();
    let needs_loader = entry.files.iter().any(|file| {
        LOADER_FOLDERS
            .iter()
            .any(|folder| file.path.starts_with(&format!("{folder}/")))
    });
    if is_new && needs_loader {
        report.notes.push(
            "Its scripts or plugins need a mod loader that reads them from beside tequila.exe."
                .to_owned(),
        );
    }
    report.installed = Some(entry.shown(enabled));
    manifest.mods.push(entry.clone());
    write_json(&places.manifest, &manifest)?;
    undo.keep();
    drop(trash);
    // (An older version may have had folders that the new one leaves empty.)
    remove_empty(root, &entry.folders);
    Ok(report)
}

/// Deletes a mod's files and the folders it leaves empty. A file that is not the
/// one that was installed, such as settings the player changed, goes to
/// `mods\removed\` instead.
pub fn uninstall(places: &Places, key: &ModKey) -> Result<()> {
    let mods_dir = places.root.join("mods");
    check_writable(&mods_dir)?;
    let mut manifest = Manifest::read(&places.manifest)?;
    let at = manifest
        .at(places, key)
        .context("This mod is not installed")?;
    let entry = manifest.mods.remove(at);
    if mods_dir.is_dir() {
        let trash = trash(&mods_dir)?;
        let mut undo = Undo::default();
        clear(&entry, &trash.0, &mut undo, |_| false)?;
        write_json(&places.manifest, &manifest)?;
        undo.keep();
    } else {
        write_json(&places.manifest, &manifest)?;
    }
    remove_empty(&places.root, &entry.folders);
    remove_room(&entry);
    Ok(())
}

pub fn set_enabled(places: &Places, key: &ModKey, enabled: bool) -> Result<()> {
    check_writable(&places.root.join("mods"))?;
    let manifest = Manifest::read(&places.manifest)?;
    let at = manifest
        .at(places, key)
        .context("This mod is not installed")?;
    let entry = &manifest.mods[at];
    ensure!(entry.enabled()?.is_some(), "This mod is not installed");
    let mut undo = Undo::default();
    switch(entry, enabled, &mut undo)?;
    undo.keep();
    if enabled {
        remove_room(entry);
    }
    Ok(())
}

// ------------------------------------------------------------- moving files --

/// Deleted with what is in it, when the change is done.
struct Trash(PathBuf);

impl Drop for Trash {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// On the same drive, so that files are moved, not copied. No engine looks into
/// folders of `mods\`.
fn trash(mods_dir: &Path) -> Result<Trash> {
    let folder = tempfile::Builder::new()
        .prefix(".marketplace-")
        .tempdir_in(mods_dir)
        .context("Creating a folder in the mods folder")?;
    Ok(Trash(folder.keep()))
}

/// Takes away all files of a mod, and gives those that were to stay.
fn clear(
    entry: &Entry,
    trash: &Path,
    undo: &mut Undo,
    keep: impl Fn(&str) -> bool,
) -> Result<Vec<String>> {
    let mut kept = Vec::new();
    for (index, file) in entry.files.iter().enumerate() {
        let Some((path, _)) = entry.locate(&file.path)? else {
            continue;
        };
        let to = if hash_file(&path)? == file.sha256 {
            let to = trash.join(index.to_string());
            fs::rename(&path, &to).with_context(|| format!("Removing {}", file.path))?;
            to
        } else if keep(&file.path) {
            kept.push(file.path.clone());
            continue;
        } else {
            move_to_removed(&entry.root.join("mods"), &path)
                .with_context(|| format!("Removing {}", file.path))?
        };
        undo.steps.push(Step::Moved(path, to));
    }
    Ok(kept)
}

fn switch(entry: &Entry, enabled: bool, undo: &mut Undo) -> Result<()> {
    for file in &entry.files {
        let (Some(waiting), Some((path, on))) =
            (entry.waiting(&file.path), entry.locate(&file.path)?)
        else {
            continue;
        };
        if on == enabled {
            continue;
        }
        let place = if enabled { &file.path } else { &waiting };
        let to = target(&entry.root, place)?;
        ensure!(
            to.symlink_metadata().is_err(),
            "{place} is there already. Remove one of the two on the Mods page"
        );
        let folder = to.parent().context("No folder to move into")?;
        let missing: Vec<PathBuf> = folder
            .ancestors()
            .take_while(|folder| folder.symlink_metadata().is_err())
            .map(Path::to_owned)
            .collect();
        for folder in missing.into_iter().rev() {
            fs::create_dir(&folder)?;
            undo.steps.push(Step::Folder(folder));
        }
        fs::rename(&path, &to).with_context(|| format!("Moving {}", file.path))?;
        undo.steps.push(Step::Moved(path, to));
    }
    Ok(())
}

/// The folders an install made, from `root`. (`mods` itself is Tequila's.)
fn made_folders(root: &Path, undo: &Undo) -> Vec<String> {
    undo.steps
        .iter()
        .filter_map(|step| match step {
            Step::Folder(folder) => folder.strip_prefix(root).ok(),
            _ => None,
        })
        .map(|folder| folder.to_string_lossy().replace('\\', "/"))
        .filter(|folder| check_place(&format!("{folder}/x")).is_ok() && folder != "mods")
        .collect()
}

/// Removes those that hold nothing any more, the innermost first.
fn remove_empty(root: &Path, folders: &[String]) {
    let folders: BTreeSet<&String> = folders.iter().collect();
    for folder in folders.into_iter().rev() {
        // (Read back from a file: checked again, and never followed as a link.)
        if check_place(&format!("{folder}/x")).is_ok()
            && let Ok(path) = target(root, folder)
        {
            let _ = fs::remove_dir(path);
        }
    }
}

/// Removes the folder a disabled mod's scripts waited in, once it is empty.
fn remove_room(entry: &Entry) {
    let room = entry
        .root
        .join("mods")
        .join(DISABLED_DIR)
        .join(entry.waiting_room());
    remove_empty_tree(&room);
}

fn remove_empty_tree(folder: &Path) {
    let Ok(meta) = folder.symlink_metadata() else {
        return;
    };
    if !meta.is_dir() {
        return;
    }
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        remove_empty_tree(&entry.path());
    }
    let _ = fs::remove_dir(folder);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        marketplace::{
            layout::{tests::zip, unpack},
            types::{Delivery, hex},
        },
        mods::{self, pe::sample},
    };
    use sha2::{Digest, Sha256};

    struct Bench {
        tmp: tempfile::TempDir,
        places: Places,
    }

    impl Bench {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().join("tequila");
            fs::create_dir_all(&root).unwrap();
            fs::write(root.join("tequila.exe"), b"exe").unwrap();
            let manifest = tmp.path().join("launcher/marketplace-installed.json");
            Bench {
                places: Places { root, manifest },
                tmp,
            }
        }

        fn put(
            &self,
            id: u64,
            version: &str,
            entries: &[(&str, &[u8])],
            overwrite: bool,
        ) -> Result<InstallReport> {
            let path = zip(&self.tmp.path().join(format!("{id}.zip")), entries);
            let (own, file) = stored(id, version);
            let new = New {
                own: &own,
                source_name: "Example",
                file: &file,
                archive_sha256: hash_file(&path)?,
                now: 1,
            };
            install(&self.places, &new, &unpack(&path, "mod.zip")?, overwrite)
        }

        fn has(&self, rel: &str) -> bool {
            self.places.root.join(rel).exists()
        }

        fn read(&self, rel: &str) -> Vec<u8> {
            fs::read(self.places.root.join(rel)).unwrap_or_else(|error| panic!("{rel}: {error}"))
        }

        fn write(&self, rel: &str, content: &[u8]) {
            let path = self.places.root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        /// Every file and folder there is.
        fn tree(&self) -> Vec<String> {
            fn walk(folder: &Path, root: &Path, all: &mut Vec<String>) {
                for entry in fs::read_dir(folder).unwrap().flatten() {
                    let path = entry.path();
                    let rel = path.strip_prefix(root).unwrap().to_string_lossy();
                    all.push(rel.replace('\\', "/"));
                    if path.is_dir() {
                        walk(&path, root, all);
                    }
                }
            }
            let mut all = Vec::new();
            walk(&self.places.root, &self.places.root, &mut all);
            all.sort();
            all
        }

        fn enabled(&self) -> Vec<bool> {
            let list = list(&self.places).unwrap();
            list.iter().map(|item| item.enabled).collect()
        }
    }

    fn key(id: u64) -> ModKey {
        ModKey::new("0123456789abcdef", &id.to_string())
    }

    fn stored(id: u64, version: &str) -> (StoredMod, ModFile) {
        let file = ModFile {
            id: version.into(),
            name: format!("mod_{version}.zip"),
            version: Some(version.into()),
            variant: "Full".into(),
            date: None,
            size_bytes: None,
            sha256: None,
            delivery: Delivery::Page { url: String::new() },
            latest: true,
        };
        (StoredMod::new(key(id), format!("Mod {id}")), file)
    }

    #[test]
    fn a_mod_lives_from_install_to_uninstall_without_a_trace() {
        let bench = Bench::new();
        let (one, two) = (sample::dll(&[]), sample::dll(&["KERNEL32.dll"]));
        bench.write("scripts/mine.luau", b"mine");
        bench.write("saves/slot1", b"save");
        fs::create_dir_all(bench.places.root.join("mods")).unwrap();
        let before = bench.tree();

        let first: &[(&str, &[u8])] = &[
            ("One.asi", &one),
            ("One.ini", b"speed=1"),
            ("One/old.dat", b"old"),
            ("scripts/one/one.luau", b"v1"),
        ];
        let report = bench.put(7, "1.0", first, false).unwrap();
        assert_eq!(report.conflicts, []);
        assert!(report.notes[0].contains("mod loader"), "{:?}", report.notes);
        let shown = report.installed.unwrap();
        assert!(shown.enabled);
        assert_eq!(
            shown.files,
            ["mods/One.asi", "mods/One.ini", "mods/One/old.dat", "scripts/one/one.luau"]
        );
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(&bench.places.manifest).unwrap()).unwrap();
        assert_eq!(json["mods"][0]["key"], key(7).to_string());
        assert_eq!(json["mods"][0]["sourceName"], "Example");
        assert_eq!(
            json["mods"][0]["files"][0]["sha256"],
            hex(&Sha256::digest(&one))
        );

        // Off: nothing of it is where something could load it.
        set_enabled(&bench.places, &key(7), false).unwrap();
        assert_eq!(bench.enabled(), [false]);
        assert!(!bench.has("mods/One.asi") && bench.has("mods/disabled/One.asi"));
        assert!(!bench.has("scripts/one/one.luau"));
        assert!(bench.has("mods/One.ini") && bench.has("scripts/mine.luau"));

        // The new version of a disabled mod is a disabled one, and the player's settings stay.
        bench.write("mods/One.ini", b"speed=9");
        let second: &[(&str, &[u8])] = &[
            ("One.asi", &two),
            ("One.ini", b"speed=2"),
            ("scripts/one/two.luau", b"v2"),
        ];
        let report = bench.put(7, "2.0", second, false).unwrap();
        assert_eq!(report.conflicts, []);
        assert!(report.notes.iter().any(|note| note.contains("Kept your existing")));
        assert_eq!(bench.enabled(), [false]);
        assert_eq!(bench.read("mods/disabled/One.asi"), two);
        assert_eq!(bench.read("mods/One.ini"), b"speed=9");
        assert!(!bench.has("mods/One/old.dat"));

        set_enabled(&bench.places, &key(7), true).unwrap();
        assert_eq!(bench.read("scripts/one/two.luau"), b"v2");
        assert!(!bench.has("scripts/one/one.luau"));
        let list = list(&bench.places).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].version.as_deref(), Some("2.0"));

        uninstall(&bench.places, &key(7)).unwrap();
        // Only the settings the player changed are kept, out of the way.
        assert_eq!(bench.read("mods/removed/One.ini"), b"speed=9");
        fs::remove_dir_all(bench.places.root.join("mods/removed")).unwrap();
        let _ = fs::remove_dir(bench.places.root.join("mods/disabled"));
        assert_eq!(bench.tree(), before);
        assert_eq!(bench.read("saves/slot1"), b"save");
        assert!(uninstall(&bench.places, &key(7)).is_err());
    }

    #[test]
    fn two_mods_with_the_same_file_are_a_question_first() {
        let bench = Bench::new();
        let (one, two) = (sample::dll(&[]), sample::dll(&["KERNEL32.dll"]));
        bench
            .put(1, "1.0", &[("A.asi", &one), ("scripts/a.luau", b"1")], false)
            .unwrap();
        bench.write("mods/B.dll", &one);
        let before = bench.tree();
        let entries: &[(&str, &[u8])] = &[("a.asi", &two), ("B.dll", &two)];
        let report = bench.put(2, "1.0", entries, false).unwrap();
        assert!(report.installed.is_none());
        assert_eq!(
            report.conflicts,
            [
                Conflict {
                    path: "mods/B.dll".into(),
                    owner: None
                },
                Conflict {
                    path: "mods/a.asi".into(),
                    owner: Some("Mod 1".into())
                }
            ]
        );
        assert_eq!(bench.tree(), before);

        // Also when the other one is switched off.
        set_enabled(&bench.places, &key(1), false).unwrap();
        let report = bench.put(2, "1.0", entries, false).unwrap();
        assert_eq!(report.conflicts[1].path, "mods/disabled/a.asi");

        let report = bench.put(2, "1.0", entries, true).unwrap();
        assert!(report.installed.is_some());
        assert_eq!(bench.read("mods/a.asi"), two);
        assert_eq!(bench.read("mods/removed/B.dll"), one);
        // The file is the second mod's now: removing the first leaves it.
        uninstall(&bench.places, &key(1)).unwrap();
        assert_eq!(bench.read("mods/a.asi"), two);
        assert!(!bench.has("scripts"));
        uninstall(&bench.places, &key(2)).unwrap();
        assert!(!bench.has("mods/a.asi") && !bench.has("mods/B.dll"));
    }

    #[test]
    fn a_change_that_fails_is_taken_back() {
        let bench = Bench::new();
        let dll = sample::dll(&[]);
        bench
            .put(1, "1.0", &[("A.asi", &dll), ("scripts/a.luau", b"1")], false)
            .unwrap();
        // The new version's last file cannot be written.
        fs::create_dir_all(bench.places.root.join("scripts/z.luau.part")).unwrap();
        let before = bench.tree();
        let entries: &[(&str, &[u8])] = &[
            ("B.asi", &dll),
            ("scripts/new/b.luau", b"2"),
            ("scripts/z.luau", b"2"),
        ];
        assert!(bench.put(1, "2.0", entries, false).is_err());
        assert_eq!(bench.tree(), before);
        assert_eq!(bench.read("scripts/a.luau"), b"1");
        let list = list(&bench.places).unwrap();
        assert_eq!(list[0].version.as_deref(), Some("1.0"));
    }

    #[test]
    fn the_mods_page_and_this_one_agree() {
        let bench = Bench::new();
        let dll = sample::dll(&[]);
        bench.put(1, "1.0", &[("A.asi", &dll)], false).unwrap();
        let mods_dir = bench.places.root.join("mods");
        larp_modman::set_enabled(&mods_dir, "A.asi", false).unwrap();
        assert_eq!(bench.enabled(), [false]);
        set_enabled(&bench.places, &key(1), true).unwrap();
        assert!(larp_modman::list(&mods_dir).unwrap()[0].enabled);
        set_enabled(&bench.places, &key(1), false).unwrap();
        assert!(!larp_modman::list(&mods_dir).unwrap()[0].enabled);
        // Removed there, it is not installed here, and can be again.
        mods::install::remove(&mods_dir, "A.asi").unwrap();
        assert!(list(&bench.places).unwrap().is_empty());
        assert!(set_enabled(&bench.places, &key(1), true).is_err());
        let again = bench.put(1, "1.0", &[("A.asi", &dll)], false).unwrap();
        assert!(again.installed.unwrap().enabled);
    }

    #[test]
    fn another_tequila_has_its_own_mods() {
        let bench = Bench::new();
        bench
            .put(1, "1.0", &[("scripts/a.luau", b"1")], false)
            .unwrap();
        let other = Places {
            root: bench.tmp.path().join("other"),
            manifest: bench.places.manifest.clone(),
        };
        assert!(list(&other).unwrap().is_empty());
        assert!(uninstall(&other, &key(1)).is_err());
        assert!(bench.has("scripts/a.luau"));
    }

    #[test]
    fn nothing_is_written_into_the_game_folder() {
        let bench = Bench::new();
        bench.write(larp_modman::GAME_EXE, b"game");
        let before = bench.tree();
        assert!(bench.put(1, "1.0", &[("scripts/a.luau", b"1")], false).is_err());
        assert_eq!(bench.tree(), before);
    }

    #[test]
    fn a_list_with_other_paths_in_it_is_refused() {
        let bench = Bench::new();
        bench
            .put(1, "1.0", &[("scripts/a.luau", b"1")], false)
            .unwrap();
        let text = fs::read_to_string(&bench.places.manifest).unwrap();
        for evil in ["../tequila/tequila.exe", "tequila.exe", "C:/Windows/x.dll"] {
            let text = text.replacen("scripts/a.luau", evil, 1);
            fs::write(&bench.places.manifest, text).unwrap();
            assert!(list(&bench.places).is_err(), "{evil}");
            assert!(uninstall(&bench.places, &key(1)).is_err(), "{evil}");
        }
        assert!(bench.has("tequila.exe"));
    }
}
