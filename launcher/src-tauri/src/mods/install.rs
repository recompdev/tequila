//! Installs mods from files, folders and .zip archives into `mods\`, and takes
//! a mod's own files away with it. The mod files themselves always go through
//! `larp-modman`, so the names and folders are the ones the engines use.
//!
//! Everything is checked before anything is written. Files are only read and
//! copied: nothing from a mod is loaded or run.
//!
//! The archive limits, the path rules, the skipped installers and the undo on
//! failure are adapted from larp-more-better v0.8.1 (LMB, GPL-3.0-or-later),
//! `launcher/apps/larp-launcher/src/mods/{router,mod}.rs`.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use larp_modman::{DISABLED_DIR, OFF_MARKER, ORDER_FILE, REMOVED_DIR, mod_kind};
use tempfile::TempDir;
use zip::ZipArchive;

use super::pe;

#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) files: usize,
    pub(crate) bytes: u64,
}

pub(crate) const LIMITS: Limits = Limits {
    files: 100_000,
    bytes: 16 * 1024 * 1024 * 1024,
};

pub(crate) const SETTINGS: &[&str] = &["ini", "json", "toml", "cfg", "txt"];
pub(crate) const PROGRAMS: &[&str] = &[
    "exe", "bat", "cmd", "com", "scr", "msi", "ps1", "vbs", "js", "reg", "lnk",
];
const DOCUMENTS: &[&str] = &[
    "md", "markdown", "mdx", "rst", "pdf", "url", "html", "htm", "rtf",
];
const DOCUMENT_NAMES: &[&str] = &[
    "readme",
    "read me",
    "read_me",
    "read-me",
    "license",
    "licence",
    "changelog",
    "change log",
    "change-log",
    "change_log",
    "credits",
];
/// Lists of checksums that releases ship to verify a download. Exact names:
/// they are never part of a mod, and two mods' lists would collide.
const CHECKSUM_LISTS: &[&str] = &[
    "sha1sums",
    "sha256sums",
    "sha512sums",
    "md5sums",
    "checksums",
];

/// What an install did, or with `conflicts`, what it would replace.
#[derive(Debug, Default)]
pub struct Outcome {
    pub installed: Vec<String>,
    /// Not empty: nothing was installed, as these are there already.
    pub conflicts: Vec<String>,
    pub notes: Vec<String>,
}

/// One file to copy; `rel` is its place in `mods\`, with `/` between folders.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) from: PathBuf,
    pub(crate) rel: String,
}

#[derive(Default)]
pub(crate) struct Plan {
    pub(crate) mods: Vec<Item>,
    pub(crate) files: Vec<Item>,
    pub(crate) notes: Vec<String>,
}

pub fn install(dir: &Path, sources: &[PathBuf], overwrite: bool) -> Result<Outcome> {
    install_within(dir, sources, overwrite, LIMITS)
}

fn install_within(
    dir: &Path,
    sources: &[PathBuf],
    overwrite: bool,
    limits: Limits,
) -> Result<Outcome> {
    check_writable(dir)?;
    ensure!(!sources.is_empty(), "Nothing was selected");
    let mut staged = Vec::new();
    let plan = plan(dir, sources, limits, &mut staged)?;

    let mut outcome = Outcome {
        notes: plan.notes,
        ..Outcome::default()
    };
    let installed = larp_modman::list(dir)?;
    for item in &plan.mods {
        if let Some(old) = installed.iter().find(|old| same(&old.name, &item.rel)) {
            outcome.conflicts.push(old.name.clone());
        }
    }
    // A mod's settings stay as the user has them; settings picked on their own
    // are meant to replace the old ones.
    let keep_settings = !plan.mods.is_empty();
    let mut copies = Vec::new();
    for item in plan.files {
        let target = target(dir, &item.rel)?;
        if target.symlink_metadata().is_err() {
            copies.push((item, target, false));
        } else if !target.is_file() {
            bail!("{} is a folder in the mods folder already", item.rel);
        } else if same_content(&item.from, &target)? {
            continue;
        } else if keep_settings && has_extension(&item.rel, SETTINGS) {
            outcome
                .notes
                .push(format!("Kept your existing {}.", item.rel));
        } else {
            outcome.conflicts.push(item.rel.clone());
            copies.push((item, target, true));
        }
    }
    if !outcome.conflicts.is_empty() {
        if !overwrite {
            outcome.notes.clear();
            return Ok(outcome);
        }
        outcome.conflicts.clear();
    }

    fs::create_dir_all(dir).context("Creating the mods folder")?;
    let mut undo = Undo::default();
    for (item, target, replace) in &copies {
        copy(dir, item, target, *replace, &mut undo)
            .with_context(|| format!("Copying {}", item.rel))?;
    }
    for item in &plan.mods {
        if let Err(error) = larp_modman::add(dir, &item.from, overwrite) {
            if !outcome.installed.is_empty() {
                // The mods that are in place need their files.
                undo.keep();
                bail!(
                    "{} could not be installed: {error}. Installed before it: {}",
                    item.rel,
                    outcome.installed.join(", ")
                );
            }
            return Err(error).with_context(|| format!("Installing {}", item.rel));
        }
        outcome.installed.push(item.rel.clone());
    }
    undo.keep();
    if plan.mods.is_empty() {
        outcome.installed = copies.into_iter().map(|(item, ..)| item.rel).collect();
    }
    Ok(outcome)
}

/// Removes a mod like `larp_modman::remove`, and moves its settings
/// (`Name.ini` and so on) and its folder (`Name\`) to `removed\` too.
pub fn remove(dir: &Path, name: &str) -> Result<()> {
    larp_modman::remove(dir, name)?;
    let stem = stem(name);
    let shared = larp_modman::list(dir)?
        .iter()
        .any(|other| same(self::stem(&other.name), stem));
    if shared {
        return Ok(());
    }
    for entry in fs::read_dir(dir)?.flatten() {
        let own = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type()?;
        let belongs = if kind.is_dir() {
            same(&own, stem)
        } else {
            kind.is_file() && same(self::stem(&own), stem) && has_extension(&own, SETTINGS)
        };
        if belongs && !is_reserved(&own) {
            move_to_removed(dir, &entry.path())
                .with_context(|| format!("{name} was removed, but {own} could not be moved"))?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- planning --

fn plan(
    dir: &Path,
    sources: &[PathBuf],
    limits: Limits,
    staged: &mut Vec<TempDir>,
) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut budget = limits;
    let mut loose = Vec::new();
    let mut without_mods = Vec::new();
    for source in sources {
        let name = display_name(source);
        let meta = source
            .symlink_metadata()
            .with_context(|| format!("{name} could not be read"))?;
        ensure!(
            !meta.file_type().is_symlink(),
            "{name} is a link; choose the file it leads to"
        );
        let is_zip = meta.is_file() && has_extension(&name, &["zip"]);
        if !is_zip {
            check_source(dir, source, &name)?;
        }
        if meta.is_dir() {
            let files = walk(source, &name, &mut budget)?;
            if files.iter().any(|item| mod_kind(&item.from).is_some()) {
                package(&name, files, &mut plan)?;
            } else {
                without_mods.push((name, files));
            }
        } else if is_zip {
            let folder = unzip(source, &name, &mut budget)?;
            let mut fresh = limits;
            let files = walk(folder.path(), &name, &mut fresh)?;
            staged.push(folder);
            package(&name, files, &mut plan)?;
        } else if has_extension(&name, &["7z", "rar", "tar", "gz"]) {
            bail!(
                "{name}: only .zip archives can be opened. Extract it first, then add the folder"
            );
        } else {
            ensure!(
                mod_kind(source).is_some() || has_extension(&name, SETTINGS),
                "{name} is not a mod. Choose a .dll, .asi or .zip file, or a folder"
            );
            spend(&mut budget, meta.len(), &name)?;
            safe_path(&name).with_context(|| format!("{name} cannot be installed"))?;
            loose.push(Item {
                from: source.clone(),
                rel: name,
            });
        }
    }

    // Files and folders picked together are one mod: VIrage.asi, VIrage.ini
    // and the folder VIrage.
    let has_loose_mod = loose.iter().any(|item| mod_kind(&item.from).is_some());
    if has_loose_mod {
        for item in &loose {
            if mod_kind(&item.from).is_some() {
                note_left_behind(item, &loose, &mut plan.notes);
            }
        }
        for (folder, files) in without_mods {
            safe_path(&folder).with_context(|| format!("{folder} cannot be installed"))?;
            loose.extend(files.into_iter().map(|item| Item {
                rel: format!("{folder}/{}", item.rel),
                ..item
            }));
        }
        package("The selection", loose, &mut plan)?;
    } else {
        if let Some((folder, _)) = without_mods.first() {
            bail!("{folder} holds no mod (.dll or .asi file)");
        }
        let installed = larp_modman::list(dir)?;
        for item in loose {
            let owner = plan
                .mods
                .iter()
                .map(|item| item.rel.as_str())
                .chain(installed.iter().map(|old| old.name.as_str()))
                .any(|name| same(stem(name), stem(&item.rel)));
            ensure!(
                owner && !is_reserved(&item.rel),
                "{} does not belong to an installed mod. Add it together with its mod",
                item.rel
            );
            plan.files.push(item);
        }
    }

    let mut seen = HashSet::new();
    for item in plan.mods.iter().chain(&plan.files) {
        ensure!(
            seen.insert(item.rel.to_lowercase()),
            "{} is in the selection twice",
            item.rel
        );
    }
    Ok(plan)
}

/// Sorts the files of one archive, folder or selection into mods and the files
/// they need, starting from the folder that holds the mods.
pub(crate) fn package(name: &str, files: Vec<Item>, plan: &mut Plan) -> Result<()> {
    let mut good = Vec::new();
    let mut refused = Vec::new();
    for (index, item) in files.iter().enumerate() {
        if mod_kind(&item.from).is_none() {
            continue;
        }
        let file = file_part(&item.rel);
        if is_engine_file(file) {
            refused.push((index, format!("{file} is part of a game engine, not a mod")));
            continue;
        }
        match pe::inspect(&item.from).with_context(|| format!("{file} could not be read"))? {
            Ok(_) => good.push(index),
            Err(pe::Fault::Not64Bit) => {
                refused.push((index, format!("{file} is not a 64-bit mod")));
            }
            Err(pe::Fault::NotDll) => {
                refused.push((index, format!("{file} is a program, not a mod")))
            }
            Err(pe::Fault::Broken) => {
                refused.push((index, format!("{file} is damaged or not a mod")))
            }
        }
    }
    let Some(depth) = good.iter().map(|index| depth(&files[*index].rel)).min() else {
        match refused.into_iter().next() {
            Some((_, why)) => bail!("{why}"),
            None => bail!("{name} holds no mod (.dll or .asi file)"),
        }
    };
    let mut roots: Vec<&str> = good
        .iter()
        .map(|index| files[*index].rel.as_str())
        .filter(|rel| self::depth(rel) == depth)
        .map(folder_part)
        .collect();
    roots.sort_unstable_by_key(|root| root.to_lowercase());
    roots.dedup_by(|a, b| same(a, b));
    ensure!(
        roots.len() == 1,
        "{name} holds mods in several folders ({}). Extract it and add the one you want",
        roots.join(", ")
    );
    let root = roots[0].to_owned();

    let mut programs = 0;
    let mut nested = 0;
    for (index, item) in files.iter().enumerate() {
        let Some(rel) = below(&item.rel, &root) else {
            continue;
        };
        if let Some((_, why)) = refused.iter().find(|(at, _)| *at == index) {
            plan.notes.push(format!("Skipped: {why}."));
            continue;
        }
        let item = Item {
            from: item.from.clone(),
            rel: rel.to_owned(),
        };
        let file = file_part(rel);
        if !rel.contains('/') && mod_kind(&item.from).is_some() {
            plan.mods.push(item);
        } else if has_extension(file, PROGRAMS) {
            programs += 1;
        } else if is_document(file) || is_clutter(rel) {
            // Not needed by the mod.
        } else if is_reserved(rel.split('/').next().unwrap_or_default()) {
            plan.notes
                .push(format!("Skipped {rel}: Tequila uses that name itself."));
        } else {
            nested += usize::from(mod_kind(&item.from).is_some());
            plan.files.push(item);
        }
    }
    if programs > 0 {
        plan.notes.push(format!(
            "{name}: programs and scripts were skipped ({programs}). Tequila only installs mod files."
        ));
    }
    if nested > 0 {
        plan.notes.push(format!(
            "{name}: DLL or ASI files in subfolders were copied ({nested}), but only the mod itself can load them."
        ));
    }
    Ok(())
}

/// Says that `Name.ini` lies beside a picked `Name.asi` and was not picked.
fn note_left_behind(item: &Item, picked: &[Item], notes: &mut Vec<String>) {
    let settings = item.from.with_extension("ini");
    let name = display_name(&settings);
    if settings.is_file() && !picked.iter().any(|other| same(&other.rel, &name)) {
        notes.push(format!(
            "{name} is beside {} but was not selected. Add it too if the mod needs it.",
            item.rel
        ));
    }
}

/// Refuses the mods folder itself and the game's own files.
fn check_source(dir: &Path, source: &Path, name: &str) -> Result<()> {
    let source = fs::canonicalize(source).with_context(|| format!("{name} could not be read"))?;
    ensure!(
        larp_modman::game_folder_of(&source).is_none(),
        "{name} is inside the game folder. Only add files that belong to a mod"
    );
    if let Ok(dir) = fs::canonicalize(dir) {
        ensure!(
            !source.starts_with(&dir),
            "{name} is in the mods folder already"
        );
        ensure!(!dir.starts_with(&source), "{name} contains the mods folder");
    }
    Ok(())
}

/// Every file in `folder`, without following links.
pub(crate) fn walk(folder: &Path, name: &str, budget: &mut Limits) -> Result<Vec<Item>> {
    let mut found = Vec::new();
    let mut open = vec![(folder.to_owned(), String::new())];
    while let Some((folder, prefix)) = open.pop() {
        for entry in fs::read_dir(&folder).with_context(|| format!("{name} could not be read"))? {
            let entry = entry?;
            let own = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("{name} holds a file name that cannot be read"))?;
            let rel = format!("{prefix}{own}");
            let kind = entry.file_type()?;
            ensure!(!kind.is_symlink(), "{name} holds a link ({rel})");
            safe_path(&rel).with_context(|| format!("{name} cannot be installed"))?;
            if kind.is_dir() {
                spend(budget, 0, name)?;
                open.push((entry.path(), format!("{rel}/")));
            } else {
                spend(budget, entry.metadata()?.len(), name)?;
                found.push(Item {
                    from: entry.path(),
                    rel,
                });
            }
        }
    }
    found.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(found)
}

pub(crate) fn spend(budget: &mut Limits, bytes: u64, name: &str) -> Result<()> {
    ensure!(budget.files > 0, "{name} holds too many files to be a mod");
    ensure!(budget.bytes >= bytes, "{name} is too large to be a mod");
    budget.files -= 1;
    budget.bytes -= bytes;
    Ok(())
}

// ---------------------------------------------------------------- archives --

/// Unpacks an archive into a new temporary folder. All entries are checked
/// before the first is written.
pub(crate) fn unzip(source: &Path, name: &str, budget: &mut Limits) -> Result<TempDir> {
    let not_opened = || format!("{name} could not be opened. It may be damaged");
    let mut archive =
        ZipArchive::new(File::open(source).with_context(not_opened)?).with_context(not_opened)?;
    ensure!(
        archive.len() <= budget.files,
        "{name} holds too many files to be a mod"
    );
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).with_context(not_opened)?;
        let raw = entry.name().to_owned();
        let bad = || format!("{name} is not safe to install");
        ensure!(
            !entry.encrypted(),
            "{name} has a password. Extract it first"
        );
        ensure!(!entry.is_symlink(), "{}: it holds a link ({raw})", bad());
        let is_dir = entry.is_dir() || raw.ends_with(['/', '\\']);
        let rel = safe_path(raw.strip_suffix(['/', '\\']).unwrap_or(&raw)).with_context(bad)?;
        spend(budget, if is_dir { 0 } else { entry.size() }, name)?;
        // Validate and count every entry, but never unpack documentation or
        // OS metadata. Their Windows aliases must not block a real payload.
        if !is_dir && (is_document(file_part(&rel)) || is_clutter(&rel)) {
            continue;
        }
        ensure!(
            seen.insert(rel.to_lowercase()),
            "{}: {rel} is in it twice",
            bad()
        );
        if !is_dir {
            entries.push((index, rel, entry.size()));
        }
    }

    let folder = tempfile::Builder::new()
        .prefix("tequila-mod-")
        .tempdir()
        .context("Creating a temporary folder")?;
    for (index, rel, size) in entries {
        let target = folder.path().join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).with_context(|| format!("Unpacking {rel}"))?;
        }
        let entry = archive.by_index(index).with_context(not_opened)?;
        let mut file = File::create_new(&target).with_context(|| format!("Unpacking {rel}"))?;
        // Never more than was announced, whatever the archive really holds.
        let written = io::copy(&mut entry.take(size.saturating_add(1)), &mut file)
            .with_context(|| format!("Unpacking {rel}"))?;
        ensure!(
            written == size,
            "{name} is damaged: {rel} has the wrong size"
        );
    }
    Ok(folder)
}

/// A path that stays inside its folder on Windows, with `/` between folders.
pub(crate) fn safe_path(raw: &str) -> Result<String> {
    let parts: Vec<&str> = raw.split(['/', '\\']).collect();
    for part in &parts {
        let safe = !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part
                .chars()
                .any(|c| c.is_control() || ":?*\"<>|".contains(c))
            && !is_device(part);
        ensure!(
            safe,
            "\"{}\" is not an allowed file name",
            raw.escape_debug()
        );
    }
    Ok(parts.join("/"))
}

/// A name that Windows takes for a device, whatever follows the first dot.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|rest| {
            let mut chars = rest.chars();
            matches!(
                chars.next(),
                Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}')
            ) && chars.next().is_none()
        })
    });
    numbered || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
}

// ----------------------------------------------------------------- writing --

/// The folders disabled mods wait in. Tequila writes the first; other tools use the second.
pub(crate) const PARKED_DIRS: [&str; 2] = [DISABLED_DIR, ".disabled"];

/// `larp-modman` refuses to change a mods folder inside the game folder. This
/// is the same check, for the files that do not go through it.
pub(crate) fn check_writable(dir: &Path) -> Result<()> {
    let parked = PARKED_DIRS.map(|name| dir.join(name));
    for folder in [dir.to_owned(), dir.join(REMOVED_DIR)]
        .into_iter()
        .chain(parked)
    {
        let real = folder
            .ancestors()
            .find_map(|part| fs::canonicalize(part).ok());
        let inside = larp_modman::game_folder_of(&folder)
            .or_else(|| real.and_then(|real| larp_modman::game_folder_of(&real)));
        ensure!(
            inside.is_none(),
            "The mods folder is inside the game folder, where Tequila never writes"
        );
    }
    Ok(())
}

/// The place of `rel` in the mods folder, refused if a link is on the way.
pub(crate) fn target(dir: &Path, rel: &str) -> Result<PathBuf> {
    let mut path = dir.to_owned();
    for part in rel.split('/') {
        path.push(part);
        if let Ok(meta) = path.symlink_metadata() {
            ensure!(
                !meta.file_type().is_symlink(),
                "{} is a link; Tequila does not write through links",
                path.display()
            );
        }
    }
    Ok(path)
}

/// A junction needs no administrator rights, unlike a symlink.
#[cfg(all(test, windows))]
pub(crate) fn junction(link: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([link, target])
        .output()
        .unwrap();
    assert!(made.status.success(), "no junction at {}", link.display());
}

/// Whether `root/name` is a `mods`, `plugins` or `scripts` folder that the
/// player keeps elsewhere and linked in, such as to share it with another
/// launcher. Such a link may be followed; one into the game folder may not.
pub(crate) fn linked_content_folder(root: &Path, name: &str) -> Result<bool> {
    let folder = root.join(name);
    if !["mods", "plugins", "scripts"]
        .iter()
        .any(|content| same(content, name))
        || !folder
            .symlink_metadata()
            .is_ok_and(|meta| meta.file_type().is_symlink())
    {
        return Ok(false);
    }
    let real = fs::canonicalize(&folder)
        .with_context(|| format!("{} is a link that leads nowhere", folder.display()))?;
    ensure!(
        real.is_dir() && larp_modman::game_folder_of(&real).is_none(),
        "{} must lead to a folder outside the game folder",
        folder.display()
    );
    Ok(true)
}

/// `target` from the installation folder, through a linked content folder.
pub(crate) fn installed_target(root: &Path, rel: &str) -> Result<PathBuf> {
    if let Some((folder, rest)) = rel.split_once('/')
        && linked_content_folder(root, folder)?
    {
        return target(&root.join(folder), rest);
    }
    target(root, rel)
}

/// VISE loads its plugins from `plugins\`, so as on the Mods page an `.asi` it would load that
/// lies in `mods\` itself goes there, with the settings named after it.
pub(crate) fn send_to_plugins(items: &mut [Item]) -> Result<()> {
    move_to_plugins(items, |_, file| Ok(super::pe::vise_plugin(file)?))
}

/// An `.asi` follows the copy that `plugins\` has, or had from this mod (`owned`; it may be
/// switched off now), so that there is only ever one. With VISE installed, ViceHook plugins go
/// there too; without it ViceHook reads them from `mods\`.
pub(crate) fn follow_plugins(root: &Path, items: &[Item], owned: &[&str]) -> Result<Vec<Item>> {
    let mut items = items.to_vec();
    let vise = [root.to_owned(), root.join("native")]
        .iter()
        .any(|dir| dir.join("vise_core.dll").is_file());
    move_to_plugins(&mut items, |name, file| {
        let there = format!("plugins/{name}");
        if root.join("plugins").join(name).is_file() || owned.iter().any(|path| same(path, &there)) {
            return Ok(true);
        }
        Ok(vise
            && super::pe::inspect(file)?
                .is_ok_and(|needs| needs.iter().any(|dll| same(dll, "vicehook.dll"))))
    })?;
    let mut seen = HashSet::new();
    for item in &items {
        ensure!(seen.insert(item.rel.to_lowercase()), "The mod holds {} twice", item.rel);
    }
    Ok(items)
}

fn move_to_plugins(
    items: &mut [Item],
    is_plugin: impl Fn(&str, &Path) -> Result<bool>,
) -> Result<()> {
    let loose = |rel: &str| {
        let name = rel.strip_prefix("mods/")?;
        (!name.contains('/')).then(|| name.to_owned())
    };
    let stem = |name: &str| name.rsplit_once('.').map(|(stem, _)| stem.to_lowercase());
    let mut plugins = HashSet::new();
    for item in items.iter() {
        if let Some(name) = loose(&item.rel)
            && has_extension(&name, &["asi"])
            && is_plugin(&name, &item.from).with_context(|| format!("{name} could not be read"))?
        {
            plugins.extend(stem(&name));
        }
    }
    for item in items {
        if let Some(name) = loose(&item.rel)
            && has_extension(&name, &["asi", "ini", "json", "toml"])
            && stem(&name).is_some_and(|stem| plugins.contains(&stem))
        {
            item.rel = format!("plugins/{name}");
        }
    }
    Ok(())
}

pub(crate) fn copy(dir: &Path, item: &Item, target: &Path, replace: bool, undo: &mut Undo) -> Result<()> {
    let parent = target.parent().context("No folder to copy into")?;
    let missing: Vec<PathBuf> = parent
        .ancestors()
        .take_while(|folder| folder.symlink_metadata().is_err())
        .map(Path::to_owned)
        .collect();
    for folder in missing.into_iter().rev() {
        fs::create_dir(&folder)?;
        undo.steps.push(Step::Folder(folder));
    }
    // Copied under another name first, so a failed copy changes nothing.
    let part = parent.join(format!("{}.part", display_name(target)));
    ensure!(
        part.symlink_metadata().is_err(),
        "{} is in the way; delete it and try again",
        part.display()
    );
    undo.steps.push(Step::File(part.clone()));
    fs::copy(&item.from, &part)?;
    if replace {
        let kept = move_to_removed(dir, target)?;
        undo.steps.push(Step::Moved(target.to_owned(), kept));
    }
    fs::rename(&part, target)?;
    undo.steps.push(Step::File(target.to_owned()));
    Ok(())
}

/// Moves a file or folder of the mods folder to `removed\`, numbering it
/// rather than replacing an earlier one, as `larp-modman` does for mods.
pub(crate) fn move_to_removed(dir: &Path, path: &Path) -> Result<PathBuf> {
    let removed = dir.join(REMOVED_DIR);
    fs::create_dir_all(&removed)?;
    let name = display_name(path);
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !path.is_dir() => {
            (stem.to_owned(), format!(".{extension}"))
        }
        _ => (name.clone(), String::new()),
    };
    let mut kept = removed.join(&name);
    let mut number = 2;
    while kept.symlink_metadata().is_ok() {
        kept = removed.join(format!("{stem} ({number}){extension}"));
        number += 1;
    }
    fs::rename(path, &kept)?;
    Ok(kept)
}

pub(crate) enum Step {
    File(PathBuf),
    Folder(PathBuf),
    /// Where a replaced file was, and where it is now.
    Moved(PathBuf, PathBuf),
}

/// Takes back an install that fails half way, unless `keep` is called.
#[derive(Default)]
pub(crate) struct Undo {
    pub(crate) steps: Vec<Step>,
}

impl Undo {
    pub(crate) fn keep(&mut self) {
        self.steps.clear();
    }
}

impl Drop for Undo {
    fn drop(&mut self) {
        for step in self.steps.drain(..).rev() {
            let _ = match step {
                Step::File(path) => fs::remove_file(path),
                // Only removes an empty folder.
                Step::Folder(path) => fs::remove_dir(path),
                Step::Moved(from, to) => fs::rename(to, from),
            };
        }
    }
}

fn same_content(a: &Path, b: &Path) -> Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let read = a.read(&mut left)?;
        if read == 0 {
            return Ok(true);
        }
        if b.read_exact(&mut right[..read]).is_err() || left[..read] != right[..read] {
            return Ok(false);
        }
    }
}

// ------------------------------------------------------------------- names --

pub(crate) fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

pub(crate) fn file_part(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

fn folder_part(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn depth(rel: &str) -> usize {
    rel.matches('/').count()
}

/// `rel` as seen from `root`, or `None` if it is not in there.
fn below<'a>(rel: &'a str, root: &str) -> Option<&'a str> {
    if root.is_empty() {
        return Some(rel);
    }
    let head = rel.get(..root.len())?;
    let rest = rel.get(root.len()..)?;
    same(head, root).then(|| rest.strip_prefix('/')).flatten()
}

pub(crate) fn has_extension(name: &str, extensions: &[&str]) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, own)| extensions.iter().any(|other| same(own, other)))
}

/// Names that `docs/mods.md` gives a meaning in the mods folder.
pub(crate) fn is_reserved(name: &str) -> bool {
    [ORDER_FILE, OFF_MARKER, REMOVED_DIR]
        .iter()
        .chain(&PARKED_DIRS)
        .any(|reserved| same(name, reserved))
}

pub(crate) fn is_document(file: &str) -> bool {
    let stem = stem(file).to_ascii_lowercase();
    let text = !file.contains('.') || has_extension(file, &["txt"]);
    has_extension(file, DOCUMENTS)
        || (text
            && (DOCUMENT_NAMES.iter().any(|name| stem.starts_with(name))
                || CHECKSUM_LISTS.contains(&stem.as_str())))
}

/// Files that Windows and macOS leave in folders and archives.
pub(crate) fn is_clutter(rel: &str) -> bool {
    let file = file_part(rel);
    rel.split('/').any(|part| same(part, "__MACOSX"))
        || file.starts_with("._")
        || [".DS_Store", "desktop.ini", "Thumbs.db"]
            .iter()
            .any(|name| same(file, name))
}

/// Files an engine brings itself, which would clash with it as a mod. The
/// graphics and controller proxies are not listed: Tequila loads those.
pub(crate) fn is_engine_file(file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    [
        "sdl3.dll",
        "d3d12core.dll",
        "d3d12sdklayers.dll",
        "vise_core.dll",
    ]
    .contains(&file.as_str())
        || (file.ends_with(".dll") && (file.starts_with("sl.") || file.starts_with("amd_ags")))
}

#[cfg(test)]
mod tests;
