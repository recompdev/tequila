//! VISE reads loose assets relative to the running executable. Native runs
//! one directory below the launcher. Keep both placements in one package so
//! the normal transaction, conflict checks and rollback cover both copies.
use super::*;

const STREAM: &[&str] = &[
    "zdd", "ztd", "zdr", "zbn", "zcd", "zft", "zpt", "zvr", "zmap", "ztyp", "zfd", "zmmd", "zmt",
];
/// Loose data that can lie in any asset folder. Plugins, programs, logs and
/// `.ini` or `.txt` control files are on none of these lists.
const DATA: &[&str] = &["panim", "wav", "ogg", "json", "bin", "xml", "meta"];
/// Also found in the folders that have no format of their own.
const MEDIA: &[&str] = &[
    "dgtex",
    "mp3",
    "flac",
    "opus",
    "awc",
    "rel",
    "dat",
    "png",
    "jpg",
    "jpeg",
    "webp",
    "dds",
    "ttf",
    "otf",
    "rpf",
    "ytd",
    "ydr",
    "ymt",
    "yft",
    "ttpf",
    "costume",
    "character",
    "shape",
    "dtx",
];

pub(super) fn recognized(rel: &str) -> bool {
    let Some((base, rest)) = rel.split_once('/') else {
        return false;
    };
    let Some((dir, file)) = rest.split_once('/') else {
        return false;
    };
    let is = |list: &[&str]| install::has_extension(file, list);
    install::same(base, "mods")
        && match dir.to_ascii_lowercase().as_str() {
            "textures" => is(&["dgtex"]) || is(DATA),
            "stream" => is(STREAM) || is(DATA),
            "audio" | "fonts" | "intimacy" | "rpf" | "common" => {
                is(STREAM) || is(DATA) || is(MEDIA)
            }
            _ if install::is_reserved(dir) => false,
            _ => is(&["ttpf", "costume", "character", "shape"]),
        }
}

/// A file name that only a mod's content has, wherever an archive puts it.
pub(super) fn content(file: &str) -> bool {
    const CONTENT: &[&str] = &[
        "asi", "dll", "lua", "luau", "dxbc", "dgtex", "panim", "rpf", "ttpf", "costume", "shape",
    ];
    install::has_extension(file, CONTENT) || install::has_extension(file, STREAM)
}

pub(super) fn active_file(rel: &str) -> bool {
    recognized(rel.strip_prefix("native/").unwrap_or(rel))
}

/// Whether the loader that reads files beside Native is there, or about to be.
fn runner(root: &Path, lib: &Library) -> bool {
    root.join("native/vise_core.dll").is_file()
        || lib
            .packages
            .values()
            .any(|p| p.enabled && p.files.contains_key("native/vise_core.dll"))
}

/// What Native reads from its own folder.
fn mirrored(rel: &str) -> bool {
    recognized(rel)
        || ["scripts/", "plugins/", "profiles/", "packages/"]
            .iter()
            .any(|a| rel.starts_with(a))
        || bundle::private(rel).is_some()
}

/// Gives a package being installed the Native copies of its assets. `admit` and
/// `apply` then treat them like its other files.
pub(super) fn mirror_incoming(root: &Path, lib: &Library, p: &mut Package) -> Result<()> {
    if !runner(root, lib) && !p.files.contains_key("native/vise_core.dll") {
        return Ok(());
    }
    let mut copies = Files::new();
    for (rel, hash) in p.files.iter().filter(|(rel, _)| recognized(rel)) {
        let target = format!("native/{rel}");
        if !p.files.keys().any(|n| install::same(n, &target)) {
            policy(&target)?;
            check(root, &target)?;
            copies.insert(target, hash.clone());
        }
    }
    p.files.extend(copies);
    Ok(())
}

/// The content the Native copy of `rel` gets, or `None` when its place is taken.
fn vacant(root: &Path, rel: &str, target: &str, hash: &str) -> Result<Option<String>> {
    if policy(target).is_err() {
        return Ok(None);
    }
    let Ok(path) = check(root, target) else {
        return Ok(None);
    };
    if path.ancestors().skip(1).any(|a| a.is_file()) {
        return Ok(None);
    }
    let source = check(root, rel)?;
    // Native gets the settings as the player has them.
    let wanted = if config_file(rel) && source.is_file() {
        remember(root, &source)?
    } else {
        hash.to_owned()
    };
    Ok(match path.try_exists() {
        Ok(false) => Some(wanted),
        Ok(true) if path.is_file() && digest(&path)? == wanted => Some(wanted),
        _ => None,
    })
}

/// Adds the missing Native copies of the library's packages. One whose place is
/// taken is skipped and noted, so that it never stops a change.
pub(super) fn mirror(root: &Path, lib: &mut Library, notes: &mut Vec<String>) -> Result<bool> {
    let full = runner(root, lib);
    if !full && !root.join("native").is_dir() {
        return Ok(false);
    }
    let claimed = claimed(&installer::claims(root));
    let owned: Set<String> = lib
        .packages
        .values()
        .flat_map(|p| p.files.keys().map(|r| filekey(r)))
        .collect();
    let mut changed = false;
    let mut skipped = Vec::new();
    for package in lib.packages.values_mut().filter(|p| !p.manual) {
        let mine: Set<String> = package.files.keys().map(|r| filekey(r)).collect();
        let mut missing = Files::new();
        for (rel, hash) in &package.files {
            let target = format!("native/{rel}");
            let key = filekey(&target);
            // Scripts and plugins run without the loader that reads the assets.
            let code = ["scripts/", "plugins/", "profiles/"]
                .iter()
                .any(|a| rel.starts_with(a));
            if !(code || full && mirrored(rel)) || mine.contains(&key) {
                continue;
            }
            let free = !owned.contains(&key) && !claimed.contains_key(&key);
            match free.then(|| vacant(root, rel, &target, hash)).transpose()?.flatten() {
                Some(hash) => {
                    missing.insert(target, hash);
                }
                None => skipped.push(target),
            }
        }
        changed |= !missing.is_empty();
        package.files.extend(missing);
    }
    if !skipped.is_empty() {
        notes.push(format!(
            "Left {} file(s) in the native folder as they were, because other files are there: {}",
            skipped.len(),
            skipped.into_iter().take(3).collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODEL: &str = "mods/stream/roads/sign.zdr";
    const TYPE: &str = "mods/stream/addon/bar.ztyp";
    const TEX: &str = "mods/textures/brands/ad.dgtex";

    fn put(base: &Path, rel: &str, data: &[u8]) -> Result<()> {
        let path = base.join(rel);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
        Ok(())
    }

    fn pack(root: &Path) -> Result<PathBuf> {
        let src = root.join("city");
        for rel in [MODEL, TYPE, TEX] {
            put(&src.join("bin"), rel, b"one")?;
        }
        Ok(src)
    }

    #[test]
    fn asset_only_package_updates_rolls_back_and_toggles_both_layouts() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        put(root, "native/vise_core.dll", b"installed")?;
        let src = pack(root)?;
        put(&src, "bin/mods/unrelated.ini", b"ignore")?;
        add(root, std::slice::from_ref(&src), false, None)?;
        let lib = read(root)?;
        let id = &lib.last;
        assert_eq!(lib.packages[id].files.len(), 6);
        assert!(!root.join("mods/unrelated.ini").exists());
        put(&src.join("bin"), TEX, b"two")?;
        add(root, &[src], true, None)?;
        assert_eq!(fs::read(root.join("native").join(TEX))?, b"two");
        action(root, "rollback", id, "")?;
        for op in ["toggle", "toggle", "remove", "rollback"] {
            action(root, op, id, "")?;
            let active = read(root)?.packages.get(id).is_some_and(|p| p.enabled);
            for base in [root.to_owned(), root.join("native")] {
                for rel in [MODEL, TYPE, TEX] {
                    assert_eq!(base.join(rel).exists(), active);
                    if active {
                        assert_eq!(fs::read(base.join(rel))?, b"one");
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn existing_packages_migrate_once_without_overwriting_manual_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = pack(root)?;
        put(&src, "bin/scripts/places.luau", b"script")?;
        add(root, &[src], false, None)?;
        let mut cmd = std::process::Command::new("unused");
        prepare(&mut cmd, root)?;
        assert!(!root.join("native").join(MODEL).exists());
        let before = fs::read(root.join(STATE))?;
        put(root, "native/vise_core.dll", b"installed")?;
        let manual = root.join("native").join(TEX);
        put(&root.join("native"), TEX, b"mine")?;
        prepare(&mut cmd, root)?;
        assert_ne!(fs::read(root.join(STATE))?, before);
        assert_eq!(fs::read(&manual)?, b"mine");
        assert_eq!(fs::read(root.join("native").join(MODEL))?, b"one");
        assert_eq!(fs::read(root.join("native/scripts/places.luau"))?, b"script");
        fs::remove_file(&manual)?;
        prepare(&mut cmd, root)?;
        assert_eq!(fs::read(&manual)?, b"one");
        let migrated = fs::read(root.join(STATE))?;
        assert_eq!(fs::read(root.join("native").join(MODEL))?, b"one");
        prepare(&mut cmd, root)?;
        assert_eq!(fs::read(root.join(STATE))?, migrated);
        Ok(())
    }

    #[test]
    fn files_copied_by_hand_are_taken_over() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        add(root, &[pack(root)?], false, None)?;
        let id = read(root)?.last;
        put(root, "native/vise_core.dll", b"installed")?;
        for rel in [MODEL, TYPE, TEX] {
            put(&root.join("native"), rel, b"one")?;
        }
        prepare(&mut std::process::Command::new("unused"), root)?;
        action(root, "toggle", &id, "")?;
        assert!(!root.join("native").join(TEX).exists());
        action(root, "toggle", &id, "")?;
        assert_eq!(fs::read(root.join("native").join(TEX))?, b"one");
        Ok(())
    }

    #[test]
    fn a_disabled_package_keeps_no_identical_native_copy() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("one");
        put(&src, "scripts/a.luau", b"a")?;
        add(root, &[src], false, None)?;
        let id = read(root)?.last;
        put(root, "native/scripts/a.luau", b"a")?;
        action(root, "toggle", &id, "")?;
        assert!(!root.join("native/scripts/a.luau").exists());
        action(root, "toggle", &id, "")?;
        assert_eq!(fs::read(root.join("native/scripts/a.luau"))?, b"a");
        Ok(())
    }

    #[test]
    fn a_changed_file_of_a_disabled_package_is_left_alone() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        add(root, &[pack(root)?], false, None)?;
        let mut old = read(root)?;
        let id = old.last.clone();
        old.packages.get_mut(&id).unwrap().enabled = false;
        save(root, STATE, &old)?;
        put(root, TEX, b"mine")?;
        put(root, "native/vise_core.dll", b"installed")?;
        prepare(&mut std::process::Command::new("unused"), root)?;
        assert_eq!(fs::read(root.join(TEX))?, b"mine");
        assert!(!root.join(MODEL).exists());
        Ok(())
    }

    #[test]
    fn disabled_legacy_package_stays_disabled_until_enabled() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        add(root, &[pack(root)?], false, None)?;
        let mut old = read(root)?;
        let id = old.last.clone();
        old.packages.get_mut(&id).unwrap().enabled = false;
        save(root, STATE, &old)?;
        put(root, "native/vise_core.dll", b"installed")?;
        prepare(&mut std::process::Command::new("unused"), root)?;
        assert!(!root.join(TEX).exists());
        assert!(!root.join("native").join(TEX).exists());
        action(root, "toggle", &id, "")?;
        assert_eq!(fs::read(root.join("native").join(TEX))?, b"one");
        Ok(())
    }

    #[test]
    fn enabling_the_runner_mirrors_older_mods_and_skips_taken_places() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("older");
        put(&src, "scripts/a.luau", b"a")?;
        put(&src, "mods/audio/hit.wav", b"wav")?;
        put(&src, "mods/common/table.meta", b"meta")?;
        add(root, &[src], false, None)?;
        put(root, "native/scripts/a.luau", b"theirs")?;
        put(root, "native/mods/common/table.meta", b"meta")?;
        let runner = root.join("runner");
        put(&runner, "vise_core.dll", &pe::sample::dll(&[]))?;
        put(&runner, "plugins/vise-luau.asi", &pe::sample::dll(&[]))?;
        let out = add(root, &[runner], false, None)?;
        assert!(out.notes.iter().any(|n| n.starts_with("Left 1 file(s)")), "{:?}", out.notes);
        assert_eq!(fs::read(root.join("native/scripts/a.luau"))?, b"theirs");
        assert_eq!(fs::read(root.join("native/mods/audio/hit.wav"))?, b"wav");
        let lib = read(root)?;
        let older = lib.packages.values().find(|p| p.id != "vise").unwrap();
        assert!(older.files.contains_key("native/mods/common/table.meta"));
        assert!(!older.files.contains_key("native/scripts/a.luau"));
        Ok(())
    }

    #[test]
    fn only_vise_data_in_the_expected_directories_is_mirrored() {
        assert!(recognized("mods/Stream/A/B.ZMAP"));
        assert!(recognized("mods/Textures/Name.DGTEX"));
        assert!(content("doom_body.TTPF") && content("doom.costume"));
        assert!(content("skin0.shape"));
        for rel in [
            "mods/audio/a.wav",
            "mods/fonts/a.ttf",
            "mods/intimacy/x/a.panim",
            "mods/rpf/a.rpf",
            "mods/common/a.meta",
            "mods/common/a.ttpf",
            "mods/common/a.costume",
            "mods/doom/doom.costume",
            "mods/doom/doom_body.ttpf",
            "mods/doom/hero.character",
            "mods/doom/skin0.shape",
            "mods/stream/a.panim",
            "mods/textures/a.json",
        ] {
            assert!(recognized(rel), "{rel}");
        }
        for rel in [
            "mods/streaming/a.zdr",
            "mods/stream/a.dll",
            "mods/stream/a.ini",
            "mods/stream/a.dgtex",
            "mods/textures/a.zdr",
            "mods/textures/a.png",
            "mods/other/a.dgtex",
            "native/mods/stream/a.zdr",
            "mods/audio/a.asi",
            "mods/audio/a.dll",
            "mods/audio/a.exe",
            "mods/audio/a.log",
            "mods/common/a.ini",
            "mods/common/a.txt",
            "mods/common/a.luau",
            "mods/compat/a.bin",
            "mods/removed/a.wav",
            "mods/disabled/a.wav",
            "mods/disabled/a.ttpf",
            "mods/.Disabled/a.costume",
            "mods/removed/a.character",
        ] {
            assert!(!recognized(rel), "{rel}");
        }
    }
}
