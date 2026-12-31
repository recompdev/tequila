//! Opens a mod's file and decides where each part of it goes, all from the
//! folder of `tequila.exe`:
//!
//! - `mods\`: `.dll` and `.asi` mods with what they need, by the same rules as
//!   "Add files…" on the Mods page (`mods/install.rs`), and what a loader reads there.
//! - `scripts\`, `plugins\`, `packages\`: what a mod loader reads. A lone `.luau` or
//!   `.lua` file is a script, and an `.asi` that a plugin loader would load is a plugin.
//!
//! Nothing can go anywhere else, so neither Tequila's own files nor the game's
//! are within reach. Everything is checked before anything is written.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use larp_modman::mod_kind;
use sevenz_rust2::{ArchiveReader, Password};
use tempfile::TempDir;

use crate::mods::{
    install::{
        Item, LIMITS, Limits, PROGRAMS, Plan, file_part, has_extension, is_clutter, is_document,
        is_engine_file, is_reserved, package, safe_path, same, send_to_plugins, spend, unzip, walk,
    },
    pe,
};

/// The folders beside `tequila.exe` that mod loaders read.
pub const LOADER_FOLDERS: &[&str] = &["scripts", "plugins", "packages"];
const SCRIPTS: &[&str] = &["luau", "lua"];
const ARCHIVES: &[&str] = &["zip", "7z", "rar"];
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// A mod's files, unpacked, and the place of each (`Item::rel`).
#[derive(Debug)]
pub struct Unpacked {
    pub items: Vec<Item>,
    pub notes: Vec<String>,
    /// Holds what was unpacked, for as long as it is needed.
    _folder: Option<TempDir>,
}

/// `name` is what the player knows the file as; `path` has the same ending.
pub fn unpack(path: &Path, name: &str) -> Result<Unpacked> {
    let mut start = Vec::new();
    File::open(path)
        .and_then(|file| file.take(8).read_to_end(&mut start))
        .with_context(|| format!("{name} could not be read"))?;
    let mut budget = LIMITS;
    // (By its first bytes: some are called .zip and are not.)
    let folder = if start.starts_with(b"PK") {
        unzip(path, name, &mut budget)?
    } else if start.starts_with(b"7z\xBC\xAF\x27\x1C") {
        un7z(path, name, &mut budget)?
    } else if start.starts_with(b"Rar!") {
        bail!(
            "{name} is a .rar archive, which Tequila cannot open. Extract it with another program, then add the folder on the Mods page"
        );
    } else {
        ensure!(
            mod_kind(Path::new(name)).is_some() || has_extension(name, SCRIPTS),
            "{name} is not an archive or a mod that Tequila can install"
        );
        let rel = safe_path(name).with_context(|| format!("{name} cannot be installed"))?;
        let mut unpacked = arrange(
            name,
            vec![Item {
                from: path.to_owned(),
                rel,
            }],
        )?;
        unpacked._folder = None;
        return Ok(unpacked);
    };
    let mut fresh = LIMITS;
    let files = walk(folder.path(), name, &mut fresh)?;
    let mut unpacked = arrange(name, files)?;
    unpacked._folder = Some(folder);
    Ok(unpacked)
}

/// Like `unzip`: all entries are checked before the first is written.
fn un7z(source: &Path, name: &str, budget: &mut Limits) -> Result<TempDir> {
    let not_opened = || format!("{name} could not be opened. It may be damaged or have a password");
    let mut archive = ArchiveReader::open(source, Password::empty()).with_context(not_opened)?;
    let entries = &archive.archive().files;
    ensure!(
        entries.len() <= budget.files,
        "{name} holds too many files to be a mod"
    );
    let bad = || format!("{name} is not safe to install");
    let mut seen = HashSet::new();
    for entry in entries {
        let raw = entry.name();
        ensure!(
            entry.windows_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
                // (The high half is a Unix file mode; this one is a link.)
                && (entry.windows_attributes() >> 16) & 0o170000 != 0o120000,
            "{}: it holds a link ({raw})",
            bad()
        );
        let rel = safe_path(raw.strip_suffix(['/', '\\']).unwrap_or(raw)).with_context(bad)?;
        let size = if entry.is_directory() { 0 } else { entry.size() };
        spend(budget, size, name)?;
        ensure!(
            seen.insert(rel.to_lowercase()),
            "{}: {rel} is in it twice",
            bad()
        );
    }

    let folder = tempfile::Builder::new()
        .prefix("tequila-mod-")
        .tempdir()
        .context("Creating a temporary folder")?;
    let mut failed = None;
    let read = archive.for_each_entries(|entry, reader| {
        if entry.is_directory() || entry.is_anti_item() {
            return Ok(true);
        }
        let result = (|| {
            let rel = safe_path(entry.name())?;
            let target = folder.path().join(&rel);
            fs::create_dir_all(target.parent().context("No folder to unpack into")?)?;
            let mut file = File::create_new(&target)?;
            // Never more than was announced, whatever the archive really holds.
            let written = io::copy(
                &mut reader.take(entry.size().saturating_add(1)),
                &mut file,
            )?;
            ensure!(written == entry.size(), "{rel} has the wrong size");
            Ok(())
        })();
        if let Err(error) = result {
            failed = Some(error);
            return Err(io::Error::other("not unpacked").into());
        }
        Ok(true)
    });
    match (failed, read) {
        (Some(error), _) => Err(error).context(format!("Unpacking {name}")),
        (None, read) => {
            read.with_context(not_opened)?;
            Ok(folder)
        }
    }
}

/// Where a file belongs when it lies in one of the known folders: how many
/// folders are above that one, and its place from it on.
fn anchored(rel: &str) -> Option<(&str, String)> {
    let mut start = 0;
    for part in rel.split('/') {
        let known = LOADER_FOLDERS
            .iter()
            .chain(&["mods"])
            .find(|folder| same(folder, part));
        let rest = &rel[start..];
        if let (Some(folder), Some((_, inside))) = (known, rest.split_once('/')) {
            return Some((&rel[..start], format!("{folder}/{inside}")));
        }
        start += part.len() + 1;
    }
    None
}

/// Finds out what kind of package it is.
fn arrange(name: &str, files: Vec<Item>) -> Result<Unpacked> {
    let is_installer = |item: &Item| {
        let file = file_part(&item.rel).to_ascii_lowercase();
        has_extension(&file, PROGRAMS) && (file.starts_with("install") || file.starts_with("setup"))
    };
    ensure!(
        !(files.iter().any(is_installer)
            && files.iter().any(|item| is_engine_file(file_part(&item.rel)))),
        "{name} is a mod loader with its own installer, not a mod. Extract it and follow its instructions"
    );
    let depth = |rel: &str| rel.matches('/').count();
    let useful = |item: &&Item| {
        !is_clutter(&item.rel)
            && !is_document(file_part(&item.rel))
            && !has_extension(&item.rel, PROGRAMS)
    };
    // The folder that stands for tequila.exe's, if there is one.
    let mut roots: Vec<&str> = files
        .iter()
        .filter(useful)
        .filter_map(|item| Some(anchored(&item.rel)?.0))
        .collect();
    roots.sort_unstable_by_key(|root| (depth(root), root.to_lowercase()));
    roots.dedup_by(|a, b| same(a, b));
    let native = files
        .iter()
        .filter(|item| mod_kind(&item.from).is_some() || mod_kind(Path::new(&item.rel)).is_some())
        .filter(|item| anchored(&item.rel).is_none())
        .map(|item| depth(&item.rel))
        .min();

    let mut plan = Plan::default();
    let mut items = Vec::new();
    match roots.first() {
        // (`Trainer.asi` with `Trainer\scripts\…` is a mod with its own folder.)
        Some(root) if native.is_none_or(|native| depth(root) <= native) => {
            let level: Vec<&str> = roots
                .iter()
                .copied()
                .filter(|other| depth(other) == depth(root))
                .collect();
            ensure!(
                level.len() == 1,
                "{name} holds several versions of the mod ({}). Extract it, then add the one you want on the Mods page",
                level
                    .iter()
                    .map(|root| root.trim_end_matches('/'))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let root = (*root).to_owned();
            split(name, &root, &files, &mut plan, &mut items)?;
        }
        _ if native.is_some() => package(name, files.clone(), &mut plan)?,
        _ => scripts(name, &files, &mut items)?,
    }
    let to_mods = plan.mods.into_iter().chain(plan.files);
    items.extend(to_mods.map(|item| Item {
        rel: format!("mods/{}", item.rel),
        ..item
    }));
    ensure!(!items.is_empty(), nothing_in(name));
    send_to_plugins(&mut items)?;

    let mut seen = HashSet::new();
    for item in &items {
        check_place(&item.rel).with_context(|| format!("{name} cannot be installed"))?;
        ensure!(
            seen.insert(item.rel.to_lowercase()),
            "{name} holds {} twice",
            item.rel
        );
    }
    items.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(Unpacked {
        items,
        notes: plan.notes,
        _folder: None,
    })
}

fn nothing_in(name: &str) -> anyhow::Error {
    anyhow!("{name} holds nothing that Tequila can install (no .dll, .asi or .luau file)")
}

/// A package made to be unpacked beside `tequila.exe`: each folder to its place.
fn split(
    name: &str,
    root: &str,
    files: &[Item],
    plan: &mut Plan,
    items: &mut Vec<Item>,
) -> Result<()> {
    let mut to_mods = Vec::new();
    let mut beside = Vec::new();
    for item in files {
        let below = item
            .rel
            .get(..root.len())
            .filter(|head| same(head, root))
            .map(|head| &item.rel[head.len()..]);
        let Some(rel) = below else {
            if !is_clutter(&item.rel) && !is_document(file_part(&item.rel)) {
                plan.notes.push(format!("Skipped: {}.", item.rel));
            }
            continue;
        };
        let place = anchored(rel).filter(|(above, _)| above.is_empty());
        let item = |rel: &str| Item {
            from: item.from.clone(),
            rel: rel.to_owned(),
        };
        match place {
            Some((_, place)) => match place.strip_prefix("mods/") {
                Some(inside) => to_mods.push(item(inside)),
                None if is_clutter(rel) => {}
                None if has_extension(rel, PROGRAMS) => {
                    plan.notes.push(format!("Skipped the program {rel}."));
                }
                None => {
                    check_library(rel, &item(rel).from)?;
                    items.push(item(&place));
                }
            },
            None => beside.push(item(rel)),
        }
    }
    let is_mod = |item: &Item| !item.rel.contains('/') && mod_kind(Path::new(&item.rel)).is_some();
    // What lies beside the folders is a mod like any other, or of no use.
    if beside.iter().any(is_mod) {
        to_mods.append(&mut beside);
    } else {
        for item in beside {
            if !is_clutter(&item.rel) && !is_document(file_part(&item.rel)) {
                plan.notes.push(format!("Skipped: {}.", item.rel));
            }
        }
    }
    let native = |item: &Item| mod_kind(Path::new(&item.rel)).is_some();
    if to_mods.iter().any(native) {
        package(name, to_mods, plan)?;
    } else {
        for item in to_mods {
            if is_clutter(&item.rel) || has_extension(&item.rel, PROGRAMS) {
                continue;
            }
            let first = item.rel.split('/').next().unwrap_or_default();
            ensure!(
                !is_reserved(first),
                "{name}: Tequila uses the name mods/{first} itself"
            );
            plan.files.push(item);
        }
    }
    Ok(())
}

/// Scripts without a folder of their own, with what lies beside and below them.
fn scripts(name: &str, files: &[Item], items: &mut Vec<Item>) -> Result<()> {
    let folder = |rel: &str| {
        rel.rsplit_once('/')
            .map_or(String::new(), |(folder, _)| format!("{folder}/"))
    };
    let mut folders: Vec<String> = files
        .iter()
        .filter(|item| has_extension(&item.rel, SCRIPTS))
        .map(|item| folder(&item.rel))
        .collect();
    folders.sort_by_key(|folder| (folder.matches('/').count(), folder.to_lowercase()));
    folders.dedup();
    let root = folders.first().ok_or_else(|| {
        let inner = files.iter().find(|item| has_extension(&item.rel, ARCHIVES));
        match inner {
            Some(inner) => anyhow!(
                "{name} holds another archive ({}). Extract it, then add what you want on the Mods page",
                inner.rel
            ),
            None => nothing_in(name),
        }
    })?;
    for item in files {
        let Some(rel) = item.rel.strip_prefix(root.as_str()) else {
            continue;
        };
        let unneeded = is_clutter(rel)
            || is_document(file_part(rel))
            || has_extension(rel, PROGRAMS)
            || has_extension(rel, ARCHIVES);
        if !unneeded {
            items.push(Item {
                from: item.from.clone(),
                rel: format!("scripts/{rel}"),
            });
        }
    }
    Ok(())
}

/// A `.dll` or `.asi` file has to be one that the game could load.
fn check_library(rel: &str, path: &Path) -> Result<()> {
    if mod_kind(Path::new(rel)).is_none() {
        return Ok(());
    }
    let file = file_part(rel);
    ensure!(
        !is_engine_file(file),
        "{file} is part of a game engine, not a mod"
    );
    match pe::inspect(path).with_context(|| format!("{file} could not be read"))? {
        Ok(_) => Ok(()),
        Err(pe::Fault::Not64Bit) => bail!("{file} is not a 64-bit mod"),
        Err(pe::Fault::NotDll) => bail!("{file} is a program, not a mod"),
        Err(pe::Fault::Broken) => bail!("{file} is damaged or not a mod"),
    }
}

/// The last word on every place: also those read back from the list of what is
/// installed go through it before a file is touched.
pub fn check_place(rel: &str) -> Result<()> {
    ensure!(safe_path(rel)? == rel, "{rel} is not a proper place");
    let (folder, inside) = rel.split_once('/').context("A mod has no files there")?;
    ensure!(
        folder == "mods" || LOADER_FOLDERS.contains(&folder),
        "{rel} is outside the folders for mods"
    );
    ensure!(
        folder != "mods" || !is_reserved(inside.split('/').next().unwrap_or_default()),
        "Tequila uses the name {rel} itself"
    );
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use std::{io::Write, path::PathBuf};

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;
    use crate::mods::pe::sample;

    pub fn zip(path: &Path, entries: &[(&str, &[u8])]) -> PathBuf {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (entry, content) in entries {
            zip.start_file(*entry, SimpleFileOptions::default())
                .unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap();
        path.to_owned()
    }

    fn seven(path: &Path, entries: &[(&str, &[u8])]) -> PathBuf {
        let mut writer = sevenz_rust2::ArchiveWriter::create(path).unwrap();
        for (name, content) in entries {
            writer
                .push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(*content))
                .unwrap();
        }
        writer.finish().unwrap();
        path.to_owned()
    }

    /// Places of a package's files; the content does not matter here.
    fn places(entries: &[&str]) -> Result<Vec<String>> {
        let tmp = tempfile::tempdir().unwrap();
        let dll = sample::dll(&[]);
        let entries: Vec<(&str, &[u8])> = entries.iter().map(|name| (*name, &dll[..])).collect();
        let path = zip(&tmp.path().join("a.zip"), &entries);
        Ok(unpack(&path, "a.zip")?
            .items
            .into_iter()
            .map(|item| item.rel)
            .collect())
    }

    fn refusal(entries: &[&str]) -> String {
        format!("{:#}", places(entries).unwrap_err())
    }

    #[test]
    fn loader_plugins_go_to_plugins() {
        let (plugin, plain) = (sample::loader_plugin(), sample::dll(&[]));
        let rels = |path: &Path| -> Vec<String> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let unpacked = unpack(path, &name).unwrap();
            unpacked.items.into_iter().map(|item| item.rel).collect()
        };
        for prefix in ["", "mods/", "Cops 1.2/"] {
            let tmp = tempfile::tempdir().unwrap();
            let names = ["Cops.asi", "Cops.ini", "Other.asi", "Helper.dll"]
                .map(|name| format!("{prefix}{name}"));
            let contents: [&[u8]; 4] = [&plugin, b"x=1", &plain, &plugin];
            let entries: Vec<_> = names.iter().map(String::as_str).zip(contents).collect();
            assert_eq!(
                rels(&zip(&tmp.path().join("a.zip"), &entries)),
                ["mods/Helper.dll", "mods/Other.asi", "plugins/Cops.asi", "plugins/Cops.ini"],
                "{prefix}"
            );
        }
        let tmp = tempfile::tempdir().unwrap();
        let lone = tmp.path().join("Cops.asi");
        fs::write(&lone, &plugin).unwrap();
        assert_eq!(rels(&lone), ["plugins/Cops.asi"]);
        // One inside a mod's own folder belongs to that mod.
        let entries: &[(&str, &[u8])] = &[("Big.asi", &plain), ("Big/Extra.asi", &plugin)];
        assert_eq!(
            rels(&zip(&tmp.path().join("b.zip"), entries)),
            ["mods/Big.asi", "mods/Big/Extra.asi"]
        );
    }

    #[test]
    fn native_mods_go_to_mods() {
        assert_eq!(
            places(&["SmartTrunk.asi", "README.txt"]).unwrap(),
            ["mods/SmartTrunk.asi"]
        );
        assert_eq!(
            places(&["Trainer 1.2/Trainer.asi", "Trainer 1.2/Trainer/scripts/a.lua"]).unwrap(),
            ["mods/Trainer.asi", "mods/Trainer/scripts/a.lua"]
        );
        assert_eq!(
            places(&["Mod/mods/One.dll", "Mod/mods/One.ini"]).unwrap(),
            ["mods/One.dll", "mods/One.ini"]
        );
        assert_eq!(
            places(&["mods/Two/Two.asi", "mods/Two/data/a.json"]).unwrap(),
            ["mods/Two.asi", "mods/data/a.json"]
        );
    }

    #[test]
    fn loader_packages_go_beside_tequila_exe() {
        assert_eq!(
            places(&["scripts/smart_trunk.luau", "readme.md"]).unwrap(),
            ["scripts/smart_trunk.luau"]
        );
        assert_eq!(
            places(&["Pack/Plugins/x.asi", "Pack/scripts/x/y.luau", "Pack/x.ini"]).unwrap(),
            ["plugins/x.asi", "scripts/x/y.luau"]
        );
        assert_eq!(
            places(&["mods/stream/car.yft", "packages/a/manifest.json"]).unwrap(),
            ["mods/stream/car.yft", "packages/a/manifest.json"]
        );
        assert_eq!(
            places(&["One.asi", "One.ini", "scripts/one.luau"]).unwrap(),
            ["mods/One.asi", "mods/One.ini", "scripts/one.luau"]
        );
    }

    #[test]
    fn lone_scripts_go_to_scripts() {
        assert_eq!(
            places(&["Camp/camp.luau", "Camp/camp.json", "Camp/run.exe"]).unwrap(),
            ["scripts/camp.json", "scripts/camp.luau"]
        );
    }

    #[test]
    fn what_cannot_be_installed_says_why() {
        assert!(refusal(&["readme.txt"]).contains("holds nothing"));
        assert!(refusal(&["inner/more.zip"]).contains("another archive"));
        assert!(refusal(&["sdl3.dll", "Install-Loader.cmd", "plugins/a.asi"]).contains("its own installer"));
        assert!(refusal(&["Full/scripts/a.luau", "Lua/scripts/a.luau"]).contains("several"));
        assert!(refusal(&["A/one.asi", "B/one.asi"]).contains("several"));
        assert!(refusal(&["mods/disabled/a.yft"]).contains("itself"));
        assert!(refusal(&["plugins/sl.common.dll"]).contains("game engine"));
        let tmp = tempfile::tempdir().unwrap();
        let rar = tmp.path().join("a.zip");
        fs::write(&rar, b"Rar!\x1a\x07\x01\x00").unwrap();
        assert!(format!("{:#}", unpack(&rar, "a.zip").unwrap_err()).contains(".rar"));
        let bad = zip(&tmp.path().join("b.zip"), &[("plugins/a.asi", b"text")]);
        assert!(format!("{:#}", unpack(&bad, "b.zip").unwrap_err()).contains("damaged"));
    }

    #[test]
    fn single_files_are_mods_too() {
        let tmp = tempfile::tempdir().unwrap();
        let dll = sample::dll(&[]);
        let place = |name: &str, content: &[u8]| {
            let path = tmp.path().join(format!("0123-{}", name.replace('/', "-")));
            fs::write(&path, content).unwrap();
            unpack(&path, name).map(|unpacked| unpacked.items[0].rel.clone())
        };
        assert_eq!(place("One.asi", &dll).unwrap(), "mods/One.asi");
        assert_eq!(place("hi.luau", b"print('hi')").unwrap(), "scripts/hi.luau");
        assert!(place("hi.exe", &dll).is_err());
        assert!(place("One.asi", b"text").is_err());
        assert!(place("../hi.luau", b"").is_err());
    }

    #[test]
    fn no_archive_reaches_out_of_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        for evil in [
            "../evil.asi",
            "mods/../../evil.asi",
            "..\\evil.asi",
            "/evil.asi",
            "\\evil.asi",
            "C:/evil.asi",
            "C:evil.asi",
            "//server/share/evil.asi",
            "scripts/a.luau:stream",
            "scripts/NUL.luau",
            "scripts/a.luau.",
        ] {
            let entries: &[(&str, &[u8])] = &[("scripts/good.luau", b"good"), (evil, b"evil")];
            for path in [
                zip(&tmp.path().join("evil.zip"), entries),
                seven(&tmp.path().join("evil.7z"), entries),
            ] {
                let error = format!("{:#}", unpack(&path, "evil").unwrap_err());
                assert!(error.contains("not safe"), "{evil}: {error}");
            }
        }
    }

    #[test]
    fn a_7z_archive_is_unpacked_like_a_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let path = seven(
            &tmp.path().join("a.7z"),
            &[("Camp/scripts/camp.luau", b"print('camp')"), ("Camp/readme.txt", b"x")],
        );
        let unpacked = unpack(&path, "a.7z").unwrap();
        assert_eq!(unpacked.items.len(), 1);
        assert_eq!(unpacked.items[0].rel, "scripts/camp.luau");
        assert_eq!(fs::read(&unpacked.items[0].from).unwrap(), b"print('camp')");
        let mut damaged = fs::read(&path).unwrap();
        let middle = damaged.len() / 2;
        damaged.truncate(middle);
        fs::write(&path, damaged).unwrap();
        assert!(unpack(&path, "a.7z").is_err());
    }

    #[test]
    fn places_from_outside_are_checked() {
        for good in ["mods/One.asi", "scripts/a/b.luau", "plugins/x.dll", "packages/p/m.json"] {
            check_place(good).unwrap();
        }
        for bad in [
            "tequila.exe",
            "native/render.pack",
            "mods",
            "mods/../tequila.exe",
            "mods/load-order.txt",
            "mods/removed/a.asi",
            "scripts\\a.luau",
            "C:/Windows/a.dll",
        ] {
            assert!(check_place(bad).is_err(), "{bad}");
        }
    }
}
