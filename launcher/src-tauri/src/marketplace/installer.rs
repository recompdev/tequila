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
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::{Context, Result, bail, ensure};
use larp_modman::{DISABLED_DIR, mod_kind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    cache::write_json,
    layout::{Unpacked, LOADER_FOLDERS, check_place},
    transfer::hash_file,
    types::{
        Conflict, InstallReport, InstalledMarketplaceMod, ModFile, ModKey, Places, StoredMod,
    },
};
use crate::mods::{ini, library};
use crate::mods::install::{
    Item, PARKED_DIRS, SETTINGS, Step, Undo, check_writable, copy, follow_plugins, has_extension,
    installed_target, move_to_removed, same,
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

/// The places a file may wait at: `waiting`, which Tequila writes, and the same under the other parked folder.
fn parked_places(waiting: &str) -> impl Iterator<Item = String> + '_ {
    let rest = waiting
        .strip_prefix("mods/")
        .and_then(|rest| rest.strip_prefix(DISABLED_DIR));
    PARKED_DIRS
        .into_iter()
        .filter_map(move |dir| rest.map(|rest| format!("mods/{dir}{rest}")))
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
        let own = installed_target(&self.root, path)?;
        if own.is_file() {
            return Ok(Some((own, true)));
        }
        let Some(waiting) = self.waiting(path) else {
            return Ok(None);
        };
        for place in parked_places(&waiting) {
            let place = installed_target(&self.root, &place)?;
            if place.is_file() {
                return Ok(Some((place, false)));
            }
        }
        Ok(None)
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
            managed: false,
            rollback_package_id: None,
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

/// An installed mod, as the Mod Manager has to know it: its files that are on
/// the disk now, also those waiting while it is disabled. Those are Marketplace's
/// alone.
pub struct Claim {
    pub title: String,
    pub version: Option<String>,
    pub enabled: bool,
    pub files: Vec<String>,
}

static MANIFEST: OnceLock<PathBuf> = OnceLock::new();
#[cfg(test)]
thread_local!(pub static TEST_MANIFEST: std::cell::RefCell<Option<PathBuf>> = Default::default());

/// Says once, at the start, where `marketplace-installed.json` is.
pub fn set_manifest(path: PathBuf) {
    let _ = MANIFEST.set(path);
}

fn manifest_path() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(path) = TEST_MANIFEST.with(|path| path.borrow().clone()) {
        return Some(path);
    }
    MANIFEST.get().cloned()
}

/// What Marketplace has beside this tequila.exe. Nothing when its list cannot be
/// read: Marketplace reports that itself, and it must not stop the game.
pub fn claims(root: &Path) -> Vec<Claim> {
    let Some(manifest) = manifest_path() else {
        return Vec::new();
    };
    let places = Places {
        root: root.to_owned(),
        manifest,
    };
    let claim = |entry: Entry| {
        let enabled = entry.enabled().ok()??;
        let files = entry
            .files
            .iter()
            .filter(|file| matches!(entry.locate(&file.path), Ok(Some(_))))
            .map(|file| file.path.clone())
            .collect();
        Some(Claim {
            title: entry.title,
            version: entry.version,
            enabled,
            files,
        })
    };
    entries(&places)
        .unwrap_or_default()
        .into_iter()
        .filter_map(claim)
        .collect()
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
    let owned: Vec<&str> = old
        .iter()
        .flat_map(|old| &old.files)
        .map(|file| file.path.as_str())
        .collect();
    let items = follow_plugins(root, &unpacked.items, &owned)?;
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
        files: items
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
    // What the Mod Manager holds is not replaced: it could no longer restore it.
    let held = library::settle(root)?;
    for item in items.iter().filter(|item| !is_old(&item.rel)) {
        if let Some((_, title)) = held.iter().find(|(path, _)| same(path, &item.rel)) {
            bail!(
                "{} belongs to {title} in Mod Manager. Remove it there first",
                item.rel
            );
        }
    }
    let mut in_the_way = Vec::new();
    for item in items.iter().filter(|item| !is_old(&item.rel)) {
        let waiting = listed(&item.rel).map(|name| format!("mods/{DISABLED_DIR}/{name}"));
        let parked = waiting.iter().flat_map(|waiting| parked_places(waiting));
        for place in std::iter::once(item.rel.clone()).chain(parked) {
            let path = installed_target(root, &place)?;
            if path.symlink_metadata().is_err() {
                continue;
            }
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
    // Install doubles as adoption only for a complete, verified, unowned match.
    // Never claim disabled copies, another source's files or a partial match.
    if old.is_none()
        && !items.is_empty()
        && new.file.sha256.as_ref() == Some(&new.archive_sha256)
        && report.conflicts.len() == items.len()
        && report.conflicts.iter().zip(&entry.files).all(|(conflict, file)| {
            conflict.owner.is_none() && conflict.path == file.path
        })
        && in_the_way.iter().zip(&entry.files).all(|(path, file)| {
            hash_file(path).is_ok_and(|hash| hash == file.sha256)
        })
    {
        report.conflicts.clear();
        report.notes.push("Linked the identical installed files without replacing them.".into());
        report.installed = Some(entry.shown(true));
        manifest.mods.push(entry);
        remember_defaults(places, unpacked)?;
        write_json(&places.manifest, &manifest)?;
        return Ok(report);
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
            has_extension(path, SETTINGS) && items.iter().any(|item| same(&item.rel, path))
        })?;
        for path in &kept {
            report.notes.push(kept_note(path));
        }
    }
    for path in in_the_way {
        let now = move_to_removed(&mods_dir, &path)
            .with_context(|| format!("Moving {} away", path.display()))?;
        undo.steps.push(Step::Moved(path, now));
    }
    for (index, item) in items.iter().enumerate() {
        if let Some(path) = kept.iter().find(|path| same(path, &item.rel)) {
            if let Some(old) = &old
                && has_extension(path, &["ini"])
                && merge_settings(places, old, path, item, &trash.0.join(format!("ini-{index}")), &mut undo)
                    .with_context(|| format!("Merging {path}"))?
            {
                report.notes.retain(|note| *note != kept_note(path));
                report.notes.push(format!("Merged your settings into {path}."));
            }
            continue;
        }
        copy(
            root,
            item,
            &installed_target(root, &item.rel)?,
            false,
            &mut undo,
        )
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
    remember_defaults(places, unpacked)?;
    write_json(&places.manifest, &manifest)?;
    undo.keep();
    drop(trash);
    // (An older version may have had folders that the new one leaves empty.)
    remove_empty(root, &entry.folders);
    Ok(report)
}

fn kept_note(path: &str) -> String {
    format!("Kept your existing {path}.")
}

/// Where the .ini files are kept as mods ship them, named by their SHA-256. An
/// update compares with them to tell the player's changes from the author's.
fn default_file(places: &Places, sha256: &str) -> Option<PathBuf> {
    (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit())).then(|| {
        places
            .manifest
            .with_file_name("marketplace-defaults")
            .join(sha256)
    })
}

fn remember_defaults(places: &Places, unpacked: &Unpacked) -> Result<()> {
    for item in &unpacked.items {
        if has_extension(&item.rel, &["ini"])
            && let Some(path) = default_file(places, &hash_file(&item.from)?)
        {
            fs::create_dir_all(path.parent().context("No folder for defaults")?)?;
            fs::copy(&item.from, path).context("Keeping the shipped settings")?;
        }
    }
    Ok(())
}

/// Puts the player's values into the new .ini, where the player's file is. The
/// old one waits in side until the change is done. False when nothing is to be
/// written, or the two are not plain .ini: the player's file then stays whole.
fn merge_settings(
    places: &Places,
    old: &Entry,
    path: &str,
    item: &Item,
    aside: &Path,
    undo: &mut Undo,
) -> Result<bool> {
    let Some((current, _)) = old.locate(path)? else {
        return Ok(false);
    };
    // Mods installed before defaults were kept have none: every value of the
    // player's then wins.
    let base = old
        .files
        .iter()
        .find(|file| same(&file.path, path))
        .and_then(|file| {
            let bytes = fs::read(default_file(places, &file.sha256)?).ok()?;
            (hex::encode(Sha256::digest(&bytes)) == file.sha256).then_some(bytes)
        });
    let user = fs::read(&current)?;
    let Some(merged) = ini::merge(base.as_deref(), &user, &fs::read(&item.from)?) else {
        return Ok(false);
    };
    if merged == user {
        return Ok(false);
    }
    let mut source = tempfile::NamedTempFile::new()?;
    source.write_all(&merged)?;
    fs::rename(&current, aside)?;
    undo.steps.push(Step::Moved(current.clone(), aside.to_owned()));
    let source = Item {
        from: source.path().to_owned(),
        rel: item.rel.clone(),
    };
    copy(&places.root, &source, &current, false, undo)?;
    Ok(true)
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
    library::settle(&places.root)?;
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

/// Removes the copy of a script or plugin in `native\`, which would still load
/// once the file at `path` is gone. A copy with other content stays.
fn drop_native_copy(root: &Path, rel: &str, path: &Path) {
    if !rel.starts_with("plugins/") && !rel.starts_with("scripts/") {
        return;
    }
    let Ok(native) = installed_target(root, &format!("native/{rel}")) else {
        return;
    };
    if let (Ok(copy), Ok(own)) = (fs::read(&native), fs::read(path)) {
        if copy != own {
            eprintln!(
                "launcher: warning: native/{rel} differs from the mod's {rel}, so it was left in place and may still load. Delete it if you do not want it."
            );
        } else if let Err(error) = fs::remove_file(&native) {
            eprintln!("launcher: {} was not removed: {error}", native.display());
        }
    }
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
        drop_native_copy(&entry.root, &file.path, &path);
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
        let to = installed_target(&entry.root, place)?;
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
        if !enabled {
            drop_native_copy(&entry.root, &file.path, &path);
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
            && let Ok(path) = installed_target(root, folder)
        {
            let _ = fs::remove_dir(path);
        }
    }
}

/// Removes the folder a disabled mod's scripts waited in, once it is empty.
fn remove_room(entry: &Entry) {
    for dir in PARKED_DIRS {
        remove_empty_tree(&entry.root.join("mods").join(dir).join(entry.waiting_room()));
    }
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
    fn verified_manual_install_links_without_replacing_files() -> Result<()> {
        let bench = Bench::new();
        let one = sample::dll(&[]);
        let two = sample::dll(&["KERNEL32.dll"]);
        let path = zip(&bench.tmp.path().join("manual.zip"), &[("One.asi", &one)]);
        let (own, mut file) = stored(1, "1");
        file.sha256 = Some(hash_file(&path)?);
        let put = || install(&bench.places, &New {
            own: &own, source_name: "Test", file: &file,
            archive_sha256: hash_file(&path)?, now: 1,
        }, &unpack(&path, "manual.zip")?, false);
        bench.write("mods/One.asi", &two);
        assert!(!put()?.conflicts.is_empty());
        bench.write("mods/One.asi", &one);
        let before = bench.tree();
        assert!(put()?.notes.iter().any(|note| note.starts_with("Linked")));
        assert_eq!(before, bench.tree());
        assert_eq!(entries(&bench.places)?.len(), 1);
        assert!(bench.put(1, "2", &[("One.asi", &two)], false)?.installed.is_some());
        assert_eq!(bench.read("mods/One.asi"), two);
        Ok(())
    }

    #[test]
    fn updates_merge_the_players_ini_values() {
        let bench = Bench::new();
        let asi = sample::dll(&[]);
        let first: &[u8] = b"[a]\r\nsize=1\r\nrate=1\r\n";
        let second: &[u8] = b"; new\r\n[a]\r\nsize=1\r\nrate=2\r\nadded=3\r\n";
        bench.put(9, "1.0", &[("One.asi", &asi), ("One.ini", first)], false).unwrap();
        bench.write("mods/One.ini", b"[a]\r\nsize=9\r\nrate=1\r\n");
        let report = bench.put(9, "2.0", &[("One.asi", &asi), ("One.ini", second)], false).unwrap();
        assert_eq!(bench.read("mods/One.ini"), b"; new\r\n[a]\r\nsize=9\r\nrate=2\r\nadded=3\r\n");
        assert_eq!(report.notes.iter().filter(|n| n.contains("One.ini")).count(), 1);
        assert!(report.notes.iter().any(|n| n.contains("Merged your settings")));
        // A file that is no .ini any more stays as the player has it.
        bench.write("mods/One.ini", b"free text");
        bench.put(9, "3.0", &[("One.asi", &asi), ("One.ini", first)], false).unwrap();
        assert_eq!(bench.read("mods/One.ini"), b"free text");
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

    #[cfg(windows)]
    #[test]
    fn linked_content_folders_stay_linked() {
        let bench = Bench::new();
        let shared = bench.tmp.path().join("shared");
        for name in ["mods", "plugins", "scripts"] {
            mods::install::junction(&bench.places.root.join(name), &shared.join(name));
        }
        let one = sample::dll(&[]);
        let files: &[(&str, &[u8])] = &[("One.asi", &one), ("scripts/one/one.luau", b"v1")];
        bench.put(7, "1.0", files, false).unwrap();
        assert!(shared.join("mods/One.asi").is_file());
        assert!(shared.join("scripts/one/one.luau").is_file());
        set_enabled(&bench.places, &key(7), false).unwrap();
        assert!(!shared.join("scripts/one/one.luau").exists());
        set_enabled(&bench.places, &key(7), true).unwrap();
        assert!(shared.join("scripts/one/one.luau").is_file());
        uninstall(&bench.places, &key(7)).unwrap();
        assert!(!shared.join("mods/One.asi").exists());
        for name in ["mods", "plugins", "scripts"] {
            let meta = bench.places.root.join(name).symlink_metadata().unwrap();
            assert!(meta.file_type().is_symlink(), "{name}");
        }
    }

    #[test]
    fn a_loader_plugin_meets_the_copy_in_plugins() {
        let bench = Bench::new();
        let (plain, plugin) = (sample::dll(&[]), sample::loader_plugin());
        bench.put(7, "1.0", &[("Cops.asi", &plain)], false).unwrap();
        bench.write("plugins/Cops.asi", b"by hand");
        let report = bench.put(7, "2.0", &[("Cops.asi", &plugin)], false).unwrap();
        assert_eq!(
            report.conflicts,
            [Conflict {
                path: "plugins/Cops.asi".into(),
                owner: None
            }]
        );
        assert!(bench.has("mods/Cops.asi"));
        bench.put(7, "2.0", &[("Cops.asi", &plugin)], true).unwrap();
        assert_eq!(bench.read("plugins/Cops.asi"), plugin);
        assert!(!bench.has("mods/Cops.asi"));
    }

    #[test]
    fn a_hook_plugin_goes_where_its_loader_reads() {
        let plugin = sample::hook_plugin();
        let bench = Bench::new();
        bench.put(7, "1.0", &[("Cash.asi", &plugin)], false).unwrap();
        assert!(bench.has("mods/Cash.asi"));

        let bench = Bench::new();
        bench.write(sample::PLUGIN_FOLDER_LOADER, b"loader");
        bench.write("plugins/Cash.asi", b"by hand");
        let report = bench.put(7, "1.0", &[("Cash.asi", &plugin)], false).unwrap();
        assert_eq!(
            report.conflicts,
            [Conflict {
                path: "plugins/Cash.asi".into(),
                owner: None
            }]
        );
        bench.put(7, "1.0", &[("Cash.asi", &plugin)], true).unwrap();
        assert_eq!(bench.read("plugins/Cash.asi"), plugin);
        assert!(!bench.has("mods/Cash.asi"));
    }

    #[test]
    fn an_asi_follows_the_copy_in_plugins() {
        let bench = Bench::new();
        let plain = sample::dll(&[]);
        bench.write("plugins/Dial.asi", b"by hand");
        let report = bench.put(7, "1.0", &[("Dial.asi", &plain)], false).unwrap();
        assert_eq!(
            report.conflicts,
            [Conflict {
                path: "plugins/Dial.asi".into(),
                owner: None
            }]
        );
        bench.put(7, "1.0", &[("Dial.asi", &plain)], true).unwrap();
        assert_eq!(bench.read("plugins/Dial.asi"), plain);
        assert!(!bench.has("mods/Dial.asi"));

        // Switched off, nothing is in plugins, and the update still belongs there.
        set_enabled(&bench.places, &key(7), false).unwrap();
        bench.put(7, "2.0", &[("Dial.asi", &plain)], false).unwrap();
        set_enabled(&bench.places, &key(7), true).unwrap();
        assert!(bench.has("plugins/Dial.asi"));
        assert!(!bench.has("mods/Dial.asi"));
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
    fn with_library(bench: &Bench) -> (PathBuf, PathBuf) {
        TEST_MANIFEST.with(|path| *path.borrow_mut() = Some(bench.places.manifest.clone()));
        let root = bench.places.root.clone();
        (root.join("mods"), root)
    }

    fn view(dir: &Path) -> serde_json::Value {
        serde_json::to_value(library::overview(dir)).unwrap()
    }

    fn pair() -> (Bench, Vec<u8>) {
        let bench = Bench::new();
        let asi = sample::dll(&[]);
        bench
            .put(1, "1", &[("mods/a.asi", &asi), ("scripts/a.luau", b"one")], false)
            .unwrap();
        (bench, asi)
    }

    #[test]
    fn native_copies_of_a_mod_are_not_listed_and_go_with_it() -> Result<()> {
        let bench = Bench::new();
        let asi = sample::dll(&[]);
        let files: [(&str, &[u8]); 3] =
            [("plugins/shop.asi", &asi), ("scripts/shop.luau", b"s"), ("mods/stream/court.zcd", b"z")];
        bench.put(42, "1.0", &files, false)?;
        let (dir, root) = with_library(&bench);
        library::put_loader(&root)?;
        let play = || library::prepare(&mut std::process::Command::new("unused"), &root);
        let there = || files.map(|(rel, _)| bench.has(&format!("native/{rel}")));
        let shown = || view(&dir)["packages"].as_array().map(Vec::len);

        play()?;
        assert_eq!(there(), [true; 3]);
        assert_eq!(shown(), Some(0), "{}", view(&dir)["packages"]);
        set_enabled(&bench.places, &key(42), false)?;
        play()?;
        assert_eq!(there(), [false; 3]);
        set_enabled(&bench.places, &key(42), true)?;
        play()?;
        assert_eq!(there(), [true; 3]);
        uninstall(&bench.places, &key(42))?;
        assert_eq!(shown(), Some(0), "{}", view(&dir)["packages"]);
        play()?;
        assert_eq!(there(), [false; 3]);
        Ok(())
    }

    #[test]
    fn the_mod_manager_leaves_marketplace_files_alone() -> Result<()> {
        let (bench, _) = pair();
        let (dir, root) = with_library(&bench);
        let shown = view(&dir);
        assert_eq!(shown["packages"], serde_json::json!([]));
        assert_eq!(shown["marketplace"][0]["enabled"], true);
        // Presets and collections switched off what they saw as manual files.
        library::action(&root, "preset", "Multiplayer", "")?;
        library::action(&root, "adopt", "", "")?;
        assert!(library::action(&root, "toggle", "a.luau", "").is_err());
        assert!(bench.has("mods/a.asi") && bench.has("scripts/a.luau"));

        set_enabled(&bench.places, &key(1), false)?;
        assert_eq!(view(&dir)["marketplace"][0]["enabled"], false);
        library::prepare(&mut std::process::Command::new("unused"), &root)?;
        uninstall(&bench.places, &key(1))?;
        assert_eq!(view(&dir)["marketplace"], serde_json::json!([]));
        Ok(())
    }

    #[test]
    fn neither_replaces_the_others_files() -> Result<()> {
        let (bench, asi) = pair();
        let (_, root) = with_library(&bench);
        let script = bench.tmp.path().join("a.luau");
        fs::write(&script, "other")?;
        for enabled in [true, false] {
            set_enabled(&bench.places, &key(1), enabled)?;
            let error = library::add(&root, std::slice::from_ref(&script), true, None)
                .unwrap_err()
                .to_string();
            assert!(error.contains("from Marketplace"), "{error}");
        }

        let other = bench.tmp.path().join("b.luau");
        fs::write(&other, "library")?;
        library::add(&root, &[other], false, None)?;
        // Also while the Mod Manager has it switched off.
        for _ in 0..2 {
            let error = bench
                .put(2, "1", &[("mods/b.asi", &asi), ("scripts/b.luau", b"market")], true)
                .unwrap_err()
                .to_string();
            assert!(error.contains("in Mod Manager"), "{error}");
            assert!(!bench.has("mods/b.asi"));
            library::action(&root, "toggle", "b.luau", "")?;
        }
        Ok(())
    }

    #[test]
    fn imported_and_switched_off_marketplace_mods_go_back() -> Result<()> {
        // As an older launcher left it: imported, or switched off there.
        for op in ["adopt", "toggle"] {
            let (bench, _) = pair();
            let dir = bench.places.root.join("mods");
            let root = bench.places.root.clone();
            TEST_MANIFEST.with(|path| *path.borrow_mut() = None);
            let id = if op == "adopt" { "" } else { "a.luau" };
            library::action(&root, op, id, "")?;
            with_library(&bench);
            if op == "toggle" {
                // Only the Mod Manager still has the script: it stays there.
                assert_eq!(view(&dir)["packages"][0]["id"], "a.luau");
                library::action(&root, "toggle", "a.luau", "")?;
            }
            assert_eq!(view(&dir)["packages"], serde_json::json!([]), "{op}");
            uninstall(&bench.places, &key(1))?;
            library::prepare(&mut std::process::Command::new("unused"), &root)?;
        }
        Ok(())
    }
}
